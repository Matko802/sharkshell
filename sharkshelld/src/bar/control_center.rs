use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tiny_skia::Pixmap;

use crate::bar::draw::Painter;
use crate::bar::icons::{Fonts, IconCache};
use crate::bar::model::{wifi_icon, Color, DaemonState, Theme, WifiNetwork};

pub const CARD_WIDTH: f32 = 356.0;
pub const TILE_COLUMNS: usize = 4;
pub const TILE_GAP: f32 = 10.0;
pub const DRAG_THRESHOLD_SQ: f32 = 36.0;
const LABEL_HEIGHTS: f32 = 14.0;
const CURVE_FAST_SPATIAL: [f32; 6] = [0.42, 1.67, 0.21, 0.9, 1.0, 1.0];
const CURVE_DEFAULT_SPATIAL: [f32; 6] = [0.38, 1.21, 0.22, 1.0, 1.0, 1.0];
const CURVE_SLOW_EFFECTS: [f32; 6] = [0.34, 0.88, 0.34, 1.0, 1.0, 1.0];
const CURVE_DEFAULT_EFFECTS: [f32; 6] = [0.34, 0.8, 0.34, 1.0, 1.0, 1.0];
const CURVE_FAST_EFFECTS: [f32; 6] = [0.31, 0.94, 0.34, 1.0, 1.0, 1.0];
const CURVE_STANDARD: [f32; 6] = [0.2, 0.0, 0.0, 1.0, 1.0, 1.0];
const DURATION_FAST_SPATIAL: Duration = Duration::from_millis(350);
const DURATION_DEFAULT_SPATIAL: Duration = Duration::from_millis(500);
const DURATION_FAST_EFFECTS: Duration = Duration::from_millis(150);
const DURATION_DEFAULT_EFFECTS: Duration = Duration::from_millis(200);
const DURATION_SLOW_EFFECTS: Duration = Duration::from_millis(300);
const DURATION_PANEL_HEIGHT: Duration = Duration::from_millis(170);
const DURATION_NET_PANEL: Duration = Duration::from_millis(240);
const DURATION_RIPPLE: Duration = Duration::from_millis(600);
const DURATION_SLIDER_WAVE_IN: Duration = Duration::from_millis(180);
const DURATION_SLIDER_WAVE_HOLD: Duration = Duration::from_millis(420);
const DURATION_SLIDER_WAVE_OUT: Duration = Duration::from_millis(180);
const DURATION_SLIDER_WAVE_CYCLE: Duration = Duration::from_millis(1400);

#[derive(Clone, Copy, Debug)]
pub(crate) enum Ease {
    Curve(&'static [f32; 6]),
    OutCubic,
}

fn bezier_eval(values: &[f32; 6], progress: f32) -> f32 {
    let u = progress.clamp(0.0, 1.0);
    if u <= 0.0 {
        return 0.0;
    }
    if u >= 1.0 {
        return values[5];
    }
    let x1 = values[0];
    let y1 = values[1];
    let x2 = values[2];
    let y2 = values[3];
    let x3 = values[4];
    let y3 = values[5];
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    for _ in 0..24 {
        let t = (lo + hi) * 0.5;
        let mt = 1.0 - t;
        let x = 3.0 * mt * mt * t * x1 + 3.0 * mt * t * t * x2 + t * t * t * x3;
        if x < u {
            lo = t;
        } else {
            hi = t;
        }
    }
    let t = (lo + hi) * 0.5;
    let mt = 1.0 - t;
    3.0 * mt * mt * t * y1 + 3.0 * mt * t * t * y2 + t * t * t * y3
}

fn ease_value(ease: Ease, progress: f32) -> f32 {
    let u = progress.clamp(0.0, 1.0);
    match ease {
        Ease::Curve(curve) => bezier_eval(curve, u),
        Ease::OutCubic => 1.0 - (1.0 - u).powi(3),
    }
}

#[derive(Clone, Debug)]
struct ScalarAnim {
    from: f32,
    to: f32,
    start: Instant,
    duration: Duration,
    ease: Ease,
}

impl ScalarAnim {
    fn new(from: f32, to: f32, now: Instant, duration: Duration, ease: Ease) -> Self {
        ScalarAnim {
            from,
            to,
            start: now,
            duration,
            ease,
        }
    }

    fn eval(&self, now: Instant) -> f32 {
        if self.duration.is_zero() {
            return self.to;
        }
        let elapsed = now.saturating_duration_since(self.start).as_secs_f32();
        let progress = elapsed / self.duration.as_secs_f32();
        if progress >= 1.0 {
            return self.to;
        }
        let eased = ease_value(self.ease, progress);
        self.from + (self.to - self.from) * eased
    }

    fn active(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) < self.duration
            && (self.to - self.from).abs() > 0.0001
    }
}

#[derive(Clone, Debug)]
struct ColorAnim {
    from: Color,
    to: Color,
    start: Instant,
    duration: Duration,
    ease: Ease,
}

impl ColorAnim {
    fn eval(&self, now: Instant) -> Color {
        if self.duration.is_zero() {
            return self.to;
        }
        let elapsed = now.saturating_duration_since(self.start).as_secs_f32();
        let progress = elapsed / self.duration.as_secs_f32();
        if progress >= 1.0 {
            return self.to;
        }
        let t = ease_value(self.ease, progress).clamp(0.0, 1.0);
        let from_a = self.from.a as f32 / 255.0;
        let to_a = self.to.a as f32 / 255.0;
        let out_a = from_a + (to_a - from_a) * t;
        if out_a <= 0.0 {
            return Color::TRANSPARENT;
        }
        let channel = |from: u8, to: u8| -> u8 {
            let premultiplied =
                from as f32 * from_a + (to as f32 * to_a - from as f32 * from_a) * t;
            (premultiplied / out_a).round().clamp(0.0, 255.0) as u8
        };
        Color {
            r: channel(self.from.r, self.to.r),
            g: channel(self.from.g, self.to.g),
            b: channel(self.from.b, self.to.b),
            a: (out_a * 255.0).round().clamp(0.0, 255.0) as u8,
        }
    }

    fn active(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) < self.duration && self.from != self.to
    }
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
struct RippleAnim {
    press_x: f32,
    press_y: f32,
    start: Instant,
    fade_start: Option<Instant>,
}

#[derive(Clone, Debug)]
struct SliderWaveAnim {
    started: Instant,
    released: Option<Instant>,
}

#[derive(Clone, Debug)]
struct PanelAnim {
    height: ScalarAnim,
    opacity: ScalarAnim,
}

#[allow(dead_code)]
fn ripple_end_radius(x: f32, y: f32, w: f32, h: f32) -> f32 {
    let d0 = x * x + y * y;
    let dx = x - w;
    let d1 = dx * dx + y * y;
    let dy = y - h;
    let d2 = x * x + dy * dy;
    let d3 = dx * dx + dy * dy;
    d0.max(d1).max(d2).max(d3).sqrt() * 1.3
}

fn snap(value: f32, scale: f32) -> f32 {
    let d = if scale > 0.0 { scale } else { 1.0 };
    (value * d).round() / d
}

#[allow(dead_code)]
fn even(value: f32, scale: f32) -> f32 {
    let d = if scale > 0.0 { scale } else { 1.0 };
    (value * d / 2.0).round() * 2.0 / d
}

#[allow(dead_code)]
fn blend(color: Color, alpha: f32) -> Color {
    Color {
        a: (color.a as f32 * alpha.clamp(0.0, 1.0)).round() as u8,
        ..color
    }
}

fn fade(color: Color, opacity: f32) -> Color {
    Color {
        a: (color.a as f32 * opacity.clamp(0.0, 1.0))
            .round()
            .clamp(0.0, 255.0) as u8,
        ..color
    }
}

fn control_radius(theme: &Theme, w: f32, h: f32) -> f32 {
    theme.shape_full().min(w.min(h) / 2.0).max(0.0)
}
fn qt_darker(color: Color, factor: f32) -> Color {
    if factor <= 0.0 {
        return Color::TRANSPARENT;
    }
    let r = color.r as f32 / 255.0;
    let g = color.g as f32 / 255.0;
    let b = color.b as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    if max <= 0.0 {
        return Color {
            r: 0,
            g: 0,
            b: 0,
            a: color.a,
        };
    }
    let mut hue = if delta <= 0.0 {
        0.0
    } else if (max - r).abs() < 1e-6 {
        60.0 * (((g - b) / delta) % 6.0)
    } else if (max - g).abs() < 1e-6 {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    if hue < 0.0 {
        hue += 360.0;
    }
    let saturation = if max > 0.0 { delta / max } else { 0.0 };
    let value = (max / factor).clamp(0.0, 1.0);
    let c = value * saturation;
    let x = c * (1.0 - ((hue / 60.0) % 2.0 - 1.0).abs());
    let m = value - c;
    let (r2, g2, b2) = if hue < 60.0 {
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
    Color {
        r: ((r2 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        g: ((g2 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        b: ((b2 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        a: color.a,
    }
}


fn rect_close(a: Rect, b: Rect) -> bool {
    (a.x - b.x).abs() < 0.01
        && (a.y - b.y).abs() < 0.01
        && (a.w - b.w).abs() < 0.01
        && (a.h - b.h).abs() < 0.01
}

fn rect_lerp(from: Rect, to: Rect, t: f32) -> Rect {
    let t = t.clamp(0.0, 1.0);
    Rect {
        x: from.x + (to.x - from.x) * t,
        y: from.y + (to.y - from.y) * t,
        w: from.w + (to.w - from.w) * t,
        h: from.h + (to.h - from.h) * t,
    }
}

fn scaled_rect(rect: Rect, zoom: f32) -> Rect {
    let w = rect.w * zoom;
    let h = rect.h * zoom;
    Rect {
        x: rect.x + (rect.w - w) / 2.0,
        y: rect.y + (rect.h - h) / 2.0,
        w,
        h,
    }
}

pub(crate) fn slider_key(id: ControlSlider) -> String {
    match id {
        ControlSlider::Volume => "slider:volume".to_string(),
        ControlSlider::Mic => "slider:mic".to_string(),
        ControlSlider::Brightness => "slider:brightness".to_string(),
        ControlSlider::Stream(id) => format!("slider:stream:{id}"),
    }
}

pub fn hit_has_ripple(hit: &ControlHit) -> bool {
    matches!(
        hit,
        ControlHit::Header(_)
            | ControlHit::VolumeMute
            | ControlHit::VolumeExpand
            | ControlHit::MicMute
            | ControlHit::StreamMute(_)
            | ControlHit::TileCircle(_)
            | ControlHit::TileBody(_)
            | ControlHit::TileRemove(_)
            | ControlHit::TileResize(_)
            | ControlHit::UnusedTile(_)
            | ControlHit::NetworkClose
            | ControlHit::NetworkRefresh
            | ControlHit::NetworkForget(_)
            | ControlHit::NetworkDisconnect(_)
    )
}

pub(crate) fn hit_key(hit: &ControlHit) -> String {
    match hit {
        ControlHit::Header(button) => format!("header:{button:?}"),
        ControlHit::VolumeMute => "volume:mute".to_string(),
        ControlHit::VolumeExpand => "volume:expand".to_string(),
        ControlHit::MicMute => "mic:mute".to_string(),
        ControlHit::Slider(id) => slider_key(*id),
        ControlHit::StreamMute(id) => format!("stream:{id}:mute"),
        ControlHit::TileCircle(id) => format!("tile:{}:circle", id.as_str()),
        ControlHit::TileBody(id) => format!("tile:{}:body", id.as_str()),
        ControlHit::TileRemove(id) => format!("tile:{}:remove", id.as_str()),
        ControlHit::TileResize(id) => format!("tile:{}:resize", id.as_str()),
        ControlHit::TileDrag(id) => format!("tile:{}:drag", id.as_str()),
        ControlHit::UnusedTile(id) => format!("unused:{}", id.as_str()),
        ControlHit::NetworkBackdrop => "network:backdrop".to_string(),
        ControlHit::NetworkPanel => "network:panel".to_string(),
        ControlHit::NetworkClose => "network:close".to_string(),
        ControlHit::NetworkRefresh => "network:refresh".to_string(),
        ControlHit::EthernetToggle(device) => format!("eth:{device}"),
        ControlHit::NetworkRow(ssid) => format!("network:row:{ssid}"),
        ControlHit::NetworkForget(ssid) => format!("network:forget:{ssid}"),
        ControlHit::NetworkDisconnect(ssid) => format!("network:disconnect:{ssid}"),
        ControlHit::PasswordInput => "password:input".to_string(),
        ControlHit::PasswordCancel => "password:cancel".to_string(),
        ControlHit::PasswordConnect => "password:connect".to_string(),
    }
}

fn js_round(value: f32) -> f32 {
    (value + 0.5).floor()
}

fn parse_int(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|item| item.trunc() as i64)),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn clamped_span(span: u8) -> u8 {
    if span == 2 { 2 } else { 1 }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TileId {
    Wifi,
    Bluetooth,
    Performance,
    Dnd,
    DarkMode,
    StaticRgb,
    Transparency,
    PauseWallpaper,
    Visualizer,
    StayAwake,
}

impl TileId {
    pub const ALL: [TileId; 10] = [
        TileId::Wifi,
        TileId::Bluetooth,
        TileId::Performance,
        TileId::Dnd,
        TileId::DarkMode,
        TileId::StaticRgb,
        TileId::Transparency,
        TileId::PauseWallpaper,
        TileId::Visualizer,
        TileId::StayAwake,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            TileId::Wifi => "wifi",
            TileId::Bluetooth => "bluetooth",
            TileId::Performance => "performance",
            TileId::Dnd => "dnd",
            TileId::DarkMode => "darkMode",
            TileId::StaticRgb => "staticRgb",
            TileId::Transparency => "transparency",
            TileId::PauseWallpaper => "pauseWallpaper",
            TileId::Visualizer => "visualizer",
            TileId::StayAwake => "stayAwake",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "wifi" => Some(TileId::Wifi),
            "bluetooth" => Some(TileId::Bluetooth),
            "performance" => Some(TileId::Performance),
            "dnd" => Some(TileId::Dnd),
            "darkMode" => Some(TileId::DarkMode),
            "staticRgb" => Some(TileId::StaticRgb),
            "transparency" => Some(TileId::Transparency),
            "pauseWallpaper" => Some(TileId::PauseWallpaper),
            "visualizer" => Some(TileId::Visualizer),
            "stayAwake" => Some(TileId::StayAwake),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tile {
    pub id: TileId,
    pub span: u8,
    pub slot: i64,
}

impl Tile {
    fn new(id: TileId, span: u8, slot: i64) -> Self {
        Tile {
            id,
            span: clamped_span(span),
            slot,
        }
    }
}

fn default_tiles() -> Vec<Tile> {
    vec![
        Tile::new(TileId::Wifi, 2, 0),
        Tile::new(TileId::Bluetooth, 1, 2),
    ]
}

pub fn slot_col(slot: i64) -> usize {
    if slot < 0 {
        return 0;
    }
    (slot as usize) % TILE_COLUMNS
}

pub fn slot_row(slot: i64) -> usize {
    if slot < 0 {
        return 0;
    }
    (slot as usize) / TILE_COLUMNS
}

pub fn tile_slots(tile: &Tile) -> Vec<usize> {
    let span = clamped_span(tile.span);
    if tile.slot < 0 {
        return Vec::new();
    }
    if span == 2 && slot_col(tile.slot) > TILE_COLUMNS - 2 {
        return Vec::new();
    }
    let slot = tile.slot as usize;
    if span == 2 {
        vec![slot, slot + 1]
    } else {
        vec![slot]
    }
}

pub fn tile_taken(tiles: &[Tile], exclude: Option<TileId>) -> HashSet<usize> {
    let mut taken = HashSet::new();
    for tile in tiles {
        if Some(tile.id) == exclude {
            continue;
        }
        for slot in tile_slots(tile) {
            taken.insert(slot);
        }
    }
    taken
}

pub fn tile_fits_at(tile: &Tile, slot: i64, taken: &HashSet<usize>) -> bool {
    if slot < 0 {
        return false;
    }
    let span = clamped_span(tile.span);
    let col = slot_col(slot);
    if span == 2 && col > TILE_COLUMNS - 2 {
        return false;
    }
    let slot_usize = slot as usize;
    if taken.contains(&slot_usize) {
        return false;
    }
    if span == 2 && taken.contains(&(slot_usize + 1)) {
        return false;
    }
    true
}

pub fn find_free_slot(tile: &Tile, taken: &HashSet<usize>, start: i64) -> i64 {
    let span = clamped_span(tile.span);
    let mut slot = start.max(0);
    loop {
        let col = slot_col(slot);
        if !(span == 2 && col > TILE_COLUMNS - 2) && tile_fits_at(tile, slot, taken) {
            return slot;
        }
        slot += 1;
    }
}

pub fn tile_from_value(value: &Value) -> Option<Tile> {
    if !value.is_object() {
        return None;
    }
    let id = value.get("id").and_then(Value::as_str)?;
    let id = TileId::parse(id)?;
    let span = match value.get("span").and_then(parse_int) {
        Some(2) => 2,
        _ => 1,
    };
    let slot = value.get("slot").and_then(parse_int).unwrap_or(-1);
    Some(Tile { id, span, slot })
}

pub fn sanitize_tiles(value: &Value) -> Vec<Tile> {
    let Some(list) = value.as_array() else {
        return Vec::new();
    };
    let mut unique = Vec::new();
    let mut seen = HashSet::new();
    for item in list {
        let Some(tile) = tile_from_value(item) else {
            continue;
        };
        if !seen.insert(tile.id) {
            continue;
        }
        unique.push(tile);
    }
    let mut placed = Vec::new();
    let mut taken = HashSet::new();
    for mut tile in unique {
        if tile.slot < 0 || !tile_fits_at(&tile, tile.slot, &taken) {
            tile.slot = find_free_slot(&tile, &taken, 0);
        }
        for slot in tile_slots(&tile) {
            taken.insert(slot);
        }
        placed.push(tile);
    }
    placed
}

pub fn tile_index(tiles: &[Tile], id: TileId) -> Option<usize> {
    tiles.iter().position(|tile| tile.id == id)
}

pub fn tile_span(tiles: &[Tile], id: TileId) -> u8 {
    tile_index(tiles, id)
        .map(|index| clamped_span(tiles[index].span))
        .unwrap_or(1)
}

pub fn unused_tile_ids(tiles: &[Tile]) -> Vec<TileId> {
    TileId::ALL
        .iter()
        .copied()
        .filter(|id| tile_index(tiles, *id).is_none())
        .collect()
}

pub fn add_tile(tiles: &mut Vec<Tile>, id: TileId) -> bool {
    if tile_index(tiles, id).is_some() {
        return false;
    }
    let taken = tile_taken(tiles, None);
    let mut start = 0;
    for slot in &taken {
        let slot = *slot as i64;
        if slot >= start {
            start = slot + 1;
        }
    }
    let mut tile = Tile::new(id, 1, 0);
    tile.slot = find_free_slot(&tile, &taken, start);
    tiles.push(tile);
    true
}

pub fn remove_tile(tiles: &mut Vec<Tile>, id: TileId) -> bool {
    let Some(index) = tile_index(tiles, id) else {
        return false;
    };
    tiles.remove(index);
    true
}

pub fn set_tile_span(tiles: &mut [Tile], id: TileId, span: u8) -> bool {
    let Some(index) = tile_index(tiles, id) else {
        return false;
    };
    let value = if span == 2 { 2 } else { 1 };
    let current = tiles[index].clone();
    if clamped_span(current.span) == value {
        return false;
    }
    let taken = tile_taken(tiles, Some(id));
    let mut next = Tile::new(id, value, current.slot);
    let mut slot = current.slot;
    if !tile_fits_at(&next, slot, &taken) {
        if value == 2 && slot >= 0 && slot_col(slot) > 0 {
            slot -= 1;
        }
        if !tile_fits_at(&next, slot, &taken) {
            slot = find_free_slot(&next, &taken, 0);
        }
    }
    next.slot = slot;
    tiles[index] = next;
    true
}

pub fn move_tile_to(tiles: &mut [Tile], id: TileId, target_slot: i64) -> bool {
    let Some(index) = tile_index(tiles, id) else {
        return false;
    };
    if target_slot < 0 {
        return false;
    }
    let tile = tiles[index].clone();
    if tile.slot == target_slot {
        return false;
    }
    let taken = tile_taken(tiles, Some(id));
    if tile_fits_at(&tile, target_slot, &taken) {
        tiles[index].slot = target_slot;
        return true;
    }
    let target = target_slot as usize;
    let Some(other_index) = tiles
        .iter()
        .enumerate()
        .find(|(other, item)| *other != index && tile_slots(item).contains(&target))
        .map(|(other, _)| other)
    else {
        return false;
    };
    let other = tiles[other_index].clone();
    let other_taken: HashSet<usize> = tiles
        .iter()
        .filter(|item| item.id != id && item.id != other.id)
        .flat_map(tile_slots)
        .collect();
    let moved = Tile {
        id: tile.id,
        span: clamped_span(tile.span),
        slot: other.slot,
    };
    let swapped = Tile {
        id: other.id,
        span: clamped_span(other.span),
        slot: tile.slot,
    };
    if !tile_fits_at(&moved, other.slot, &other_taken)
        || !tile_fits_at(&swapped, tile.slot, &other_taken)
    {
        return false;
    }
    tiles[index] = moved;
    tiles[other_index] = swapped;
    true
}

pub fn drag_passed_threshold(dx: f32, dy: f32) -> bool {
    dx * dx + dy * dy >= DRAG_THRESHOLD_SQ
}

pub fn tile_drag_target_slot(tile: &Tile, dx: f32, dy: f32, slot_size: f32, gap: f32) -> i64 {
    let span = clamped_span(tile.span);
    let step = slot_size + gap;
    if !(step > 0.0) || tile.slot < 0 {
        return if tile.slot >= 0 { tile.slot } else { -1 };
    }
    let origin_col = slot_col(tile.slot) as f32;
    let origin_row = slot_row(tile.slot) as f32;
    let max_col = (TILE_COLUMNS as i64 - span as i64) as f32;
    let col = js_round((origin_col * step + dx) / step).clamp(0.0, max_col);
    let row = js_round((origin_row * step + dy) / step).max(0.0);
    (row * TILE_COLUMNS as f32 + col) as i64
}

pub fn tiles_to_json(tiles: &[Tile]) -> Value {
    Value::Array(
        tiles
            .iter()
            .map(|tile| {
                json!({
                    "id": tile.id.as_str(),
                    "span": clamped_span(tile.span),
                    "slot": tile.slot,
                })
            })
            .collect(),
    )
}

pub fn tiles_persist_message(tiles: &[Tile]) -> Value {
    json!({
        "op": "settings.store.set",
        "section": "quickSettings",
        "key": "tiles",
        "value": tiles_to_json(tiles),
    })
}

pub fn bluetooth_on(daemon: &DaemonState) -> bool {
    daemon.bluetooth.available && daemon.bluetooth.enabled
}

pub fn wifi_toggle_checked(daemon: &DaemonState) -> bool {
    if !daemon.net_wifi_pending.is_empty() {
        daemon.net_wifi_pending == "on"
    } else {
        daemon.net_radio == "enabled"
    }
}

pub fn eth_connected(state: &str) -> bool {
    state.starts_with("connected")
}

pub fn eth_usable(state: &str) -> bool {
    state != "unavailable" && state != "unmanaged"
}

pub fn eth_checked(daemon: &DaemonState, name: &str) -> bool {
    if let Some(value) = daemon.net_eth_pending.get(name) {
        return *value;
    }
    daemon
        .net_eth
        .iter()
        .find(|device| device.name == name)
        .is_some_and(|device| eth_connected(&device.state))
}

pub fn any_ethernet_connected(daemon: &DaemonState) -> bool {
    daemon
        .net_eth
        .iter()
        .any(|device| eth_checked(daemon, &device.name))
}

pub fn network_icon(daemon: &DaemonState) -> &'static str {
    if !daemon.net_wifi_present {
        return "network-wired";
    }
    if daemon.net_kind == "eth" {
        return "network-wired";
    }
    if wifi_toggle_checked(daemon) {
        wifi_icon(daemon.net_sig)
    } else {
        "wifi-off"
    }
}

pub fn network_checked(daemon: &DaemonState) -> bool {
    if daemon.net_wifi_present {
        wifi_toggle_checked(daemon)
    } else {
        any_ethernet_connected(daemon)
    }
}

pub fn perf_mode_name(daemon: &DaemonState) -> &'static str {
    if daemon.perf_mode == "performance" {
        "Performance"
    } else if daemon.perf_mode == "power-saver" {
        "Power Saver"
    } else {
        "Balanced"
    }
}

pub fn audio_mic_icon(daemon: &DaemonState) -> &'static str {
    if daemon.audio.mic_muted {
        "mic-muted"
    } else {
        "mic"
    }
}

pub fn stream_icon(level: f64, muted: bool) -> &'static str {
    if muted {
        "audio-volume-muted"
    } else if level <= 0.3 {
        "audio-volume-low"
    } else if level < 0.65 {
        "audio-volume-medium"
    } else {
        "audio-volume-high"
    }
}

pub fn brightness_icon(brightness: f32) -> &'static str {
    if brightness < 0.25 {
        "brightness-low"
    } else {
        "brightness-high"
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TilePresentation {
    pub label: &'static str,
    pub icon: &'static str,
    pub checked: bool,
    pub interactive: bool,
}

pub fn tile_presentation(id: TileId, daemon: &DaemonState) -> TilePresentation {
    match id {
        TileId::Wifi => TilePresentation {
            label: if daemon.net_wifi_present {
                "Wi-Fi"
            } else {
                "Ethernet"
            },
            icon: network_icon(daemon),
            checked: network_checked(daemon),
            interactive: true,
        },
        TileId::Bluetooth => TilePresentation {
            label: "Bluetooth",
            icon: if bluetooth_on(daemon) {
                "bluetooth"
            } else {
                "bluetooth-off"
            },
            checked: bluetooth_on(daemon),
            interactive: daemon.bluetooth.available,
        },
        TileId::Performance => TilePresentation {
            label: perf_mode_name(daemon),
            icon: if daemon.perf_mode == "performance" {
                "cpu"
            } else if daemon.perf_mode == "power-saver" {
                "hibernate"
            } else {
                "tune"
            },
            checked: true,
            interactive: true,
        },
        TileId::Dnd => TilePresentation {
            label: "Do Not Disturb",
            icon: "do-not-disturb-on",
            checked: daemon.notif_dnd,
            interactive: true,
        },
        TileId::DarkMode => TilePresentation {
            label: "Dark Mode",
            icon: if daemon.theme.dark {
                "dark-mode"
            } else {
                "light-mode"
            },
            checked: daemon.theme.dark,
            interactive: true,
        },
        TileId::StaticRgb => TilePresentation {
            label: "Static Colors",
            icon: "brightness",
            checked: daemon.rgb_enabled,
            interactive: daemon.rgb_available,
        },
        TileId::Transparency => TilePresentation {
            label: "Transparency",
            icon: "opacity",
            checked: daemon.theme.transparent,
            interactive: true,
        },
        TileId::PauseWallpaper => TilePresentation {
            label: "Pause Wallpaper",
            icon: if daemon.wallpaper_pause_mode == "off" {
                "player-play"
            } else {
                "player-pause"
            },
            checked: daemon.wallpaper_pause_mode != "off",
            interactive: true,
        },
        TileId::Visualizer => TilePresentation {
            label: "Visualizer",
            icon: "equalizer",
            checked: daemon.vis_topbar,
            interactive: daemon.vis_available,
        },
        TileId::StayAwake => TilePresentation {
            label: "Stay Awake",
            icon: if daemon.idle_stay_awake {
                "coffee"
            } else {
                "coffee-off"
            },
            checked: daemon.idle_stay_awake,
            interactive: true,
        },
    }
}

pub fn tile_label(id: TileId, daemon: &DaemonState) -> &'static str {
    tile_presentation(id, daemon).label
}

pub fn tile_icon(id: TileId, daemon: &DaemonState) -> &'static str {
    tile_presentation(id, daemon).icon
}

pub fn tile_interactive(id: TileId, daemon: &DaemonState) -> bool {
    tile_presentation(id, daemon).interactive
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlSlider {
    Volume,
    Mic,
    Brightness,
    Stream(i64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum CardAction {
    HeaderSettings,
    HeaderPower,
    SliderDrag {
        delta: i64,
    },
    ToggleTile(TileId),
    VolumeMute,
    MicMute,
    StreamMute {
        id: i64,
    },
    NetworkScan,
    NetworkDisconnect {
        ssid: String,
    },
    EthernetToggle {
        device: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActionOutcome {
    pub messages: Vec<Value>,
    pub spawn_power: bool,
}

impl ActionOutcome {
    fn message(message: Value) -> Self {
        ActionOutcome {
            messages: vec![message],
            spawn_power: false,
        }
    }
}

pub fn slider_message(id: ControlSlider, value: f32) -> Value {
    slider_message_opt(id, value, None)
}

pub fn slider_message_with_seq(id: ControlSlider, value: f32, seq: i64) -> Value {
    slider_message_opt(id, value, Some(seq))
}

fn slider_message_opt(id: ControlSlider, value: f32, seq: Option<i64>) -> Value {
    let value = if value.is_finite() { value } else { 0.0 };
    match id {
        ControlSlider::Volume => {
            let pct = (value.clamp(0.0, 1.0) * 100.0).round() as i64;
            let mut message = json!({"op": "audio.setVol", "value": pct});
            if let Some(seq) = seq {
                message["seq"] = json!(seq);
            }
            message
        }
        ControlSlider::Mic => {
            let pct = (value.clamp(0.0, 1.0) * 100.0).round() as i64;
            let mut message = json!({"op": "audio.setMicVol", "value": pct});
            if let Some(seq) = seq {
                message["seq"] = json!(seq);
            }
            message
        }
        ControlSlider::Brightness => {
            let clamped = value.clamp(0.0, 1.0);
            json!({"op": "brightness.set", "value": clamped})
        }
        ControlSlider::Stream(id) => {
            let pct = (value.clamp(0.0, 1.0) * 100.0).round() as i64;
            let mut message = json!({"op": "audio.setStreamVol", "id": id, "value": pct});
            if let Some(seq) = seq {
                message["seq"] = json!(seq);
            }
            message
        }
    }
}

pub fn wheel_slider_target(shown: f32, notches: f32) -> f32 {
    (shown + notches * 0.05).clamp(0.0, 1.0)
}

pub fn slider_target(daemon: &DaemonState, id: ControlSlider) -> f32 {
    let value = match id {
        ControlSlider::Volume => daemon.audio.vol as f32 / 100.0,
        ControlSlider::Mic => daemon.audio.mic_vol as f32 / 100.0,
        ControlSlider::Brightness => daemon.brightness,
        ControlSlider::Stream(stream_id) => daemon
            .audio
            .streams
            .iter()
            .find(|stream| stream.id == stream_id)
            .map(|stream| stream.level as f32)
            .unwrap_or(0.0),
    };
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[derive(Clone, Debug)]
struct PendingSlider {
    id: ControlSlider,
    value: f32,
    seq: Option<i64>,
}

pub fn apply_slider_drag_delta(current: i64, delta: i64) -> i64 {
    current.saturating_add(delta).max(0)
}

#[derive(Clone, Debug)]
pub struct SliderQueue {
    next_seq: i64,
    pending: Vec<PendingSlider>,
    deadline: Option<Instant>,
}

impl SliderQueue {
    pub fn new(next_seq: i64) -> Self {
        SliderQueue {
            next_seq: next_seq.max(1),
            pending: Vec::new(),
            deadline: None,
        }
    }

    pub fn queue(&mut self, id: ControlSlider, value: f32, now: Instant) -> Duration {
        let seq = if matches!(id, ControlSlider::Brightness) {
            None
        } else {
            let seq = self.next_seq;
            self.next_seq = self.next_seq.saturating_add(1);
            Some(seq)
        };
        if let Some(entry) = self.pending.iter_mut().find(|entry| entry.id == id) {
            entry.value = value;
            entry.seq = seq;
        } else {
            self.pending.push(PendingSlider { id, value, seq });
        }
        let deadline = *self.deadline.get_or_insert_with(|| now + Duration::from_millis(30));
        deadline.saturating_duration_since(now)
    }

    pub fn next_due(&self) -> Option<Instant> {
        self.deadline
    }

    pub fn flush_due(&mut self, now: Instant) -> Vec<Value> {
        match self.deadline {
            Some(deadline) if now >= deadline => self.flush_all(),
            _ => Vec::new(),
        }
    }

    pub fn flush_all(&mut self) -> Vec<Value> {
        self.deadline = None;
        self.pending
            .drain(..)
            .map(|entry| match entry.seq {
                Some(seq) => slider_message_with_seq(entry.id, entry.value, seq),
                None => slider_message(entry.id, entry.value),
            })
            .collect()
    }
}

pub fn tile_toggle_message(id: TileId, daemon: &DaemonState) -> Option<Value> {
    if !tile_interactive(id, daemon) {
        return None;
    }
    match id {
        TileId::Wifi => None,
        TileId::Bluetooth => Some(json!({
            "op": "bluetooth.setEnabled",
            "enabled": !bluetooth_on(daemon),
        })),
        TileId::Performance => Some(json!({"op": "perf.cycle"})),
        TileId::Dnd => Some(json!({
            "op": "notif.dnd",
            "value": !daemon.notif_dnd,
        })),
        TileId::DarkMode => Some(json!({
            "op": "theme.setDark",
            "dark": !daemon.theme.dark,
        })),
        TileId::StaticRgb => Some(json!({
            "op": "rgb.setEnabled",
            "enabled": !daemon.rgb_enabled,
        })),
        TileId::Transparency => Some(json!({"op": "transparency.toggle"})),
        TileId::PauseWallpaper => Some(json!({
            "op": "wallpaper.setPauseMode",
            "mode": if daemon.wallpaper_pause_mode == "off" {
                "fullscreen"
            } else {
                "off"
            },
        })),
        TileId::Visualizer => Some(json!({
            "op": "visualizer.setTopbar",
            "value": !daemon.vis_topbar,
        })),
        TileId::StayAwake => Some(json!({
            "op": "idle.setStayAwake",
            "value": !daemon.idle_stay_awake,
        })),
    }
}

pub fn wifi_toggle_message(daemon: &DaemonState) -> Value {
    let on = !wifi_toggle_checked(daemon);
    json!({"op": "net.toggleWifi", "on": on})
}

pub fn scan_message(daemon: &DaemonState) -> Option<Value> {
    if !daemon.net_wifi_present || !wifi_toggle_checked(daemon) {
        return None;
    }
    Some(json!({"op": "net.scan"}))
}

pub fn network_row_is_active(daemon: &DaemonState, network: &WifiNetwork) -> bool {
    network.active || network.ssid == daemon.net_active_ssid
}

pub fn network_row_needs_password(daemon: &DaemonState, network: &WifiNetwork) -> bool {
    network.secure
        && (!daemon.net_known_ssids.contains(&network.ssid)
            || network.ssid == daemon.net_failed_ssid)
}

pub fn connect_message(daemon: &DaemonState, ssid: &str, password: &str) -> Option<Value> {
    if ssid.is_empty() || !daemon.net_connecting.is_empty() {
        return None;
    }
    if ssid == daemon.net_active_ssid {
        return None;
    }
    if daemon
        .net_networks
        .iter()
        .any(|network| network.ssid == ssid && network.active)
    {
        return None;
    }
    Some(json!({
        "op": "net.connect",
        "ssid": ssid,
        "password": password,
    }))
}

pub fn forget_message(daemon: &DaemonState, ssid: &str) -> Option<Value> {
    if !daemon.net_known_ssids.iter().any(|item| item == ssid) {
        return None;
    }
    Some(json!({"op": "net.forget", "ssid": ssid}))
}

pub fn disconnect_message(daemon: &DaemonState, ssid: &str) -> Option<Value> {
    if !daemon.net_wifi_present || !daemon.net_connecting.is_empty() {
        return None;
    }
    let active = daemon.net_active_ssid == ssid
        || daemon
            .net_networks
            .iter()
            .any(|network| network.ssid == ssid && network.active);
    if ssid.is_empty() || !active {
        return None;
    }
    Some(json!({"op": "net.disconnect", "ssid": ssid}))
}

pub fn ethernet_toggle_message(daemon: &DaemonState, device: &str) -> Option<Value> {
    let entry = daemon.net_eth.iter().find(|item| item.name == device)?;
    if !eth_usable(&entry.state) {
        return None;
    }
    Some(json!({
        "op": "net.setEthernet",
        "device": device,
        "on": !eth_checked(daemon, device),
    }))
}

pub fn map_action(action: CardAction, daemon: &DaemonState, screen: Option<&str>) -> ActionOutcome {
    match action {
        CardAction::HeaderSettings => ActionOutcome::message(json!({
            "op": "ui.settings.openTab",
            "tab": 0,
            "screen": screen.unwrap_or(""),
        })),
        CardAction::HeaderPower => ActionOutcome {
            messages: vec![json!({"op": "ui.control.close"})],
            spawn_power: true,
        },
        CardAction::SliderDrag { delta } => {
            if delta == 0 {
                ActionOutcome::default()
            } else {
                ActionOutcome::message(json!({
                    "op": "ui.control.sliderDrags",
                    "delta": delta,
                }))
            }
        }
        CardAction::ToggleTile(id) => match tile_toggle_message(id, daemon) {
            Some(message) => ActionOutcome::message(message),
            None => ActionOutcome::default(),
        },
        CardAction::VolumeMute => {
            ActionOutcome::message(json!({"op": "audio.toggleMute"}))
        }
        CardAction::MicMute => {
            ActionOutcome::message(json!({"op": "audio.toggleMicMute"}))
        }
        CardAction::StreamMute { id } => {
            ActionOutcome::message(json!({"op": "audio.toggleStreamMute", "id": id}))
        }
        CardAction::NetworkScan => match scan_message(daemon) {
            Some(message) => ActionOutcome::message(message),
            None => ActionOutcome::default(),
        },
        CardAction::NetworkDisconnect { ssid } => match disconnect_message(daemon, &ssid) {
            Some(message) => ActionOutcome::message(message),
            None => ActionOutcome::default(),
        },
        CardAction::EthernetToggle { device } => match ethernet_toggle_message(daemon, &device) {
            Some(message) => ActionOutcome::message(message),
            None => ActionOutcome::default(),
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasswordKey {
    Backspace,
    Enter,
    Escape,
}

#[derive(Clone, Debug)]
pub struct ControlCenter {
    pub active: bool,
    pub editing: bool,
    pub volume_expanded: bool,
    pub net_expanded: bool,
    pub tiles: Vec<Tile>,
    pub drag_tile: Option<TileId>,
    pub drag_target_slot: i64,
    pub drag_start: (f32, f32),
    pub drag_pointer: (f32, f32),
    pub password_for: String,
    pub password_input: String,
    pub scroll: f32,
    pub net_scroll: f32,
    pub hover: Option<ControlHit>,
    pub pressed: Option<ControlHit>,
    pub press_pos: Option<(f32, f32)>,
    pub connecting_step: usize,
    connecting_ssid: String,
    connecting_since: Instant,
    pub slider_dragging: Option<ControlSlider>,
    pub slider_drag_value: f32,
    slider_held: HashMap<String, (f32, Instant)>,
    slider_anims: HashMap<String, ScalarAnim>,
    slider_waves: HashMap<String, SliderWaveAnim>,
    slider_shown: HashMap<String, f32>,
    ripples: HashMap<String, RippleAnim>,
    color_anims: HashMap<String, ColorAnim>,
    scalar_anims: HashMap<String, ScalarAnim>,
    panel_anims: HashMap<String, PanelAnim>,
    grid_anim: Option<ScalarAnim>,
    seen_tiles: HashSet<TileId>,
    tile_seeded: bool,
    tile_grid_origin: Option<f32>,
    tile_enter: HashMap<TileId, Instant>,
    tile_snapshots: HashMap<TileId, TileSnapshot>,
    exiting_tiles: Vec<ExitingTile>,
}

#[derive(Clone, Debug)]
struct TileMove {
    from: Rect,
    start: Instant,
}

#[derive(Clone, Debug)]
struct TileSnapshot {
    tile: Tile,
    rect: Rect,
    label: String,
    icon: &'static str,
    checked: bool,
    interactive: bool,
    move_anim: Option<TileMove>,
}

#[derive(Clone, Debug)]
struct ExitingTile {
    snapshot: TileSnapshot,
    start: Instant,
}

impl Default for ControlCenter {
    fn default() -> Self {
        let now = Instant::now();
        ControlCenter {
            active: false,
            editing: false,
            volume_expanded: false,
            net_expanded: false,
            tiles: default_tiles(),
            drag_tile: None,
            drag_target_slot: -1,
            drag_start: (0.0, 0.0),
            drag_pointer: (0.0, 0.0),
            password_for: String::new(),
            password_input: String::new(),
            scroll: 0.0,
            net_scroll: 0.0,
            hover: None,
            pressed: None,
            press_pos: None,
            connecting_step: 0,
            connecting_ssid: String::new(),
            connecting_since: now,
            slider_dragging: None,
            slider_drag_value: 0.0,
            slider_held: HashMap::new(),
            slider_anims: HashMap::new(),
            slider_waves: HashMap::new(),
            slider_shown: HashMap::new(),
            ripples: HashMap::new(),
            color_anims: HashMap::new(),
            scalar_anims: HashMap::new(),
            panel_anims: HashMap::new(),
            grid_anim: None,
            seen_tiles: HashSet::new(),
            tile_seeded: false,
            tile_grid_origin: None,
            tile_enter: HashMap::new(),
            tile_snapshots: HashMap::new(),
            exiting_tiles: Vec::new(),
        }
    }
}

impl ControlCenter {
    pub fn reset_for_open(&mut self) {
        self.net_expanded = false;
        self.volume_expanded = false;
        self.password_for.clear();
        self.password_input.clear();
        self.editing = false;
        self.scroll = 0.0;
        self.net_scroll = 0.0;
        self.hover = None;
        self.pressed = None;
        self.press_pos = None;
        self.slider_dragging = None;
        self.slider_drag_value = 0.0;
        self.slider_held.clear();
        self.slider_anims.clear();
        self.slider_waves.clear();
        self.slider_shown.clear();
        self.ripples.clear();
        self.color_anims.clear();
        self.scalar_anims.clear();
        self.panel_anims.clear();
        self.grid_anim = None;
        self.seen_tiles.clear();
        self.tile_seeded = false;
        self.tile_grid_origin = None;
        self.tile_enter.clear();
        self.tile_snapshots.clear();
        self.exiting_tiles.clear();
        self.connecting_ssid.clear();
        self.connecting_step = 0;
        self.connecting_since = Instant::now();
        self.cancel_tile_drag();
    }

    pub fn set_active(&mut self, active: bool) {
        if active && !self.active {
            self.reset_for_open();
        }
        self.active = active;
    }

    pub fn sync_from_daemon(&mut self, daemon: &DaemonState) {
        if !self.has_audio_streams(daemon) {
            self.volume_expanded = false;
        }
    }

    pub fn load_tiles(&mut self, settings_data: &Value) -> bool {
        let stored = settings_data
            .get("quickSettings")
            .and_then(|value| value.get("tiles"));
        let Some(Value::Array(_)) = stored else {
            return false;
        };
        let next = sanitize_tiles(stored.unwrap_or(&Value::Null));
        if next == self.tiles {
            return false;
        }
        self.tiles = next;
        true
    }

    pub fn persist_tiles_message(&self) -> Value {
        tiles_persist_message(&self.tiles)
    }

    pub fn has_audio_streams(&self, daemon: &DaemonState) -> bool {
        !daemon.audio.streams.is_empty()
    }

    pub fn tile_span(&self, id: TileId) -> u8 {
        tile_span(&self.tiles, id)
    }

    pub fn unused_tiles(&self) -> Vec<TileId> {
        unused_tile_ids(&self.tiles)
    }

    pub fn add_tile(&mut self, id: TileId) -> bool {
        add_tile(&mut self.tiles, id)
    }

    pub fn remove_tile(&mut self, id: TileId) -> bool {
        remove_tile(&mut self.tiles, id)
    }

    pub fn set_tile_span(&mut self, id: TileId, span: u8) -> bool {
        set_tile_span(&mut self.tiles, id, span)
    }

    pub fn move_tile_to(&mut self, id: TileId, target_slot: i64) -> bool {
        move_tile_to(&mut self.tiles, id, target_slot)
    }

    pub fn toggle_editing(&mut self) {
        self.editing = !self.editing;
        if self.editing {
            self.net_expanded = false;
        } else {
            self.cancel_tile_drag();
        }
    }

    pub fn close_network_panel(&mut self) {
        self.net_expanded = false;
    }

    pub fn begin_tile_drag(&mut self, id: TileId, x: f32, y: f32) {
        let Some(index) = tile_index(&self.tiles, id) else {
            return;
        };
        let slot = self.tiles[index].slot;
        self.drag_tile = Some(id);
        self.drag_target_slot = if slot >= 0 { slot } else { 0 };
        self.drag_start = (x, y);
        self.drag_pointer = (x, y);
    }

    pub fn update_tile_drag(&mut self, x: f32, y: f32, slot_size: f32, gap: f32) {
        let Some(id) = self.drag_tile else {
            return;
        };
        let Some(index) = tile_index(&self.tiles, id) else {
            return;
        };
        self.drag_pointer = (x, y);
        let dx = x - self.drag_start.0;
        let dy = y - self.drag_start.1;
        self.drag_target_slot = tile_drag_target_slot(&self.tiles[index], dx, dy, slot_size, gap);
    }

    pub fn cancel_tile_drag(&mut self) {
        self.drag_tile = None;
        self.drag_target_slot = -1;
        self.drag_start = (0.0, 0.0);
        self.drag_pointer = (0.0, 0.0);
    }

    pub fn end_tile_drag(&mut self) -> bool {
        let Some(id) = self.drag_tile else {
            return false;
        };
        let target = self.drag_target_slot;
        let changed = if target >= 0 {
            self.move_tile_to(id, target)
        } else {
            false
        };
        self.cancel_tile_drag();
        changed
    }

    pub fn drag_offset(&self) -> (f32, f32) {
        if self.drag_tile.is_some() {
            (
                self.drag_pointer.0 - self.drag_start.0,
                self.drag_pointer.1 - self.drag_start.1,
            )
        } else {
            (0.0, 0.0)
        }
    }

    pub fn activate_hit(
        &mut self,
        hit: &ControlHit,
        daemon: &DaemonState,
        screen: Option<&str>,
    ) -> ActionOutcome {
        match hit {
            ControlHit::Header(button) => match button {
                HeaderButton::Settings => map_action(CardAction::HeaderSettings, daemon, screen),
                HeaderButton::Edit => {
                    self.toggle_editing();
                    ActionOutcome::default()
                }
                HeaderButton::Power => map_action(CardAction::HeaderPower, daemon, screen),
            },
            ControlHit::VolumeMute => map_action(CardAction::VolumeMute, daemon, screen),
            ControlHit::VolumeExpand => {
                self.volume_expanded = !self.volume_expanded;
                ActionOutcome::default()
            }
            ControlHit::MicMute => map_action(CardAction::MicMute, daemon, screen),
            ControlHit::StreamMute(id) => {
                map_action(CardAction::StreamMute { id: *id }, daemon, screen)
            }
            ControlHit::Slider(_) | ControlHit::TileDrag(_) | ControlHit::PasswordInput => {
                ActionOutcome::default()
            }
            ControlHit::TileCircle(id) | ControlHit::TileBody(id) => {
                if self.editing {
                    return ActionOutcome::default();
                }
                if *id == TileId::Wifi {
                    let message = if matches!(hit, ControlHit::TileCircle(_)) {
                        self.network_circle_click(daemon)
                    } else {
                        self.network_body_click(daemon)
                    };
                    message.map(ActionOutcome::message).unwrap_or_default()
                } else {
                    map_action(CardAction::ToggleTile(*id), daemon, screen)
                }
            }
            ControlHit::TileRemove(id) => {
                if self.remove_tile(*id) {
                    ActionOutcome::message(self.persist_tiles_message())
                } else {
                    ActionOutcome::default()
                }
            }
            ControlHit::TileResize(id) => {
                let span = if self.tile_span(*id) == 2 { 1 } else { 2 };
                if self.set_tile_span(*id, span) {
                    ActionOutcome::message(self.persist_tiles_message())
                } else {
                    ActionOutcome::default()
                }
            }
            ControlHit::UnusedTile(id) => {
                if self.add_tile(*id) {
                    ActionOutcome::message(self.persist_tiles_message())
                } else {
                    ActionOutcome::default()
                }
            }
            ControlHit::NetworkBackdrop => {
                self.close_network_panel();
                ActionOutcome::default()
            }
            ControlHit::NetworkPanel => ActionOutcome::default(),
            ControlHit::NetworkClose => {
                self.close_network_panel();
                ActionOutcome::default()
            }
            ControlHit::NetworkRefresh => map_action(CardAction::NetworkScan, daemon, screen),
            ControlHit::EthernetToggle(device) => map_action(
                CardAction::EthernetToggle {
                    device: device.clone(),
                },
                daemon,
                screen,
            ),
            ControlHit::NetworkRow(ssid) => self
                .click_network_row(daemon, ssid)
                .map(ActionOutcome::message)
                .unwrap_or_default(),
            ControlHit::NetworkForget(ssid) => self
                .forget_network(daemon, ssid)
                .map(ActionOutcome::message)
                .unwrap_or_default(),
            ControlHit::NetworkDisconnect(ssid) => map_action(
                CardAction::NetworkDisconnect {
                    ssid: ssid.clone(),
                },
                daemon,
                screen,
            ),
            ControlHit::PasswordCancel => {
                self.password_cancel();
                ActionOutcome::default()
            }
            ControlHit::PasswordConnect => self
                .submit_password(daemon)
                .map(ActionOutcome::message)
                .unwrap_or_default(),
        }
    }

    pub fn network_circle_click(&mut self, daemon: &DaemonState) -> Option<Value> {
        if daemon.net_wifi_present {
            let message = wifi_toggle_message(daemon);
            if wifi_toggle_checked(daemon) {
                self.net_expanded = false;
            }
            Some(message)
        } else {
            self.net_expanded = !self.net_expanded;
            None
        }
    }

    pub fn network_body_click(&mut self, daemon: &DaemonState) -> Option<Value> {
        let message = if daemon.net_wifi_present && !wifi_toggle_checked(daemon) {
            Some(wifi_toggle_message(daemon))
        } else {
            None
        };
        self.net_expanded = !self.net_expanded;
        message
    }

    pub fn click_network_row(&mut self, daemon: &DaemonState, ssid: &str) -> Option<Value> {
        if !daemon.net_connecting.is_empty() {
            return None;
        }
        let network = daemon.net_networks.iter().find(|item| item.ssid == ssid)?;
        if network_row_is_active(daemon, network) {
            return None;
        }
        if network_row_needs_password(daemon, network) {
            self.password_for = ssid.to_string();
            self.password_input.clear();
            return None;
        }
        connect_message(daemon, ssid, "")
    }

    pub fn forget_network(&mut self, daemon: &DaemonState, ssid: &str) -> Option<Value> {
        forget_message(daemon, ssid)
    }

    pub fn password_push(&mut self, ch: char) {
        if !self.password_for.is_empty() {
            self.password_input.push(ch);
        }
    }

    pub fn password_backspace(&mut self) {
        if !self.password_for.is_empty() {
            self.password_input.pop();
        }
    }

    pub fn password_cancel(&mut self) {
        self.password_for.clear();
        self.password_input.clear();
    }

    pub fn submit_password(&mut self, daemon: &DaemonState) -> Option<Value> {
        if self.password_for.is_empty() {
            return None;
        }
        let ssid = std::mem::take(&mut self.password_for);
        let password = std::mem::take(&mut self.password_input);
        connect_message(daemon, &ssid, &password)
    }

    pub fn password_key(&mut self, daemon: &DaemonState, key: PasswordKey) -> Option<Value> {
        match key {
            PasswordKey::Backspace => {
                self.password_backspace();
                None
            }
            PasswordKey::Enter => self.submit_password(daemon),
            PasswordKey::Escape => {
                self.password_cancel();
                None
            }
        }
    }

    pub(crate) fn color_anim(
        &mut self,
        key: &str,
        target: Color,
        now: Instant,
        duration: Duration,
        ease: Ease,
    ) -> Color {
        if !self.color_anims.contains_key(key) {
            self.color_anims.insert(
                key.to_string(),
                ColorAnim {
                    from: target,
                    to: target,
                    start: now,
                    duration,
                    ease,
                },
            );
            return target;
        }
        let current = self.color_anims.get(key).unwrap();
        if current.to != target {
            let from = current.eval(now);
            let anim = ColorAnim {
                from,
                to: target,
                start: now,
                duration,
                ease,
            };
            let value = anim.eval(now);
            self.color_anims.insert(key.to_string(), anim);
            return value;
        }
        current.eval(now)
    }

    pub(crate) fn scalar_anim(
        &mut self,
        key: &str,
        target: f32,
        now: Instant,
        duration: Duration,
        ease: Ease,
    ) -> f32 {
        if let Some(anim) = self.scalar_anims.get(key) {
            if (anim.to - target).abs() > 0.0001 {
                let from = anim.eval(now);
                self.scalar_anims.insert(
                    key.to_string(),
                    ScalarAnim::new(from, target, now, duration, ease),
                );
                return from;
            }
            return anim.eval(now);
        }
        self.scalar_anims.insert(
            key.to_string(),
            ScalarAnim::new(target, target, now, duration, ease),
        );
        target
    }

    pub fn clear_ripples(&mut self) -> bool {
        let had = !self.ripples.is_empty();
        self.ripples.clear();
        had
    }

    pub fn start_ripple(&mut self, key: &str, press_x: f32, press_y: f32, now: Instant) {
        self.ripples.retain(|_, ripple| {
            if let Some(start) = ripple.fade_start {
                now.saturating_duration_since(start) < DURATION_SLOW_EFFECTS
            } else {
                now.saturating_duration_since(ripple.start) < DURATION_RIPPLE
            }
        });
        self.ripples.insert(
            key.to_string(),
            RippleAnim {
                press_x,
                press_y,
                start: now,
                fade_start: None,
            },
        );
    }

    #[allow(dead_code)]
    pub fn ripple(
        &mut self,
        key: &str,
        width: f32,
        height: f32,
        now: Instant,
        pressed: bool,
    ) -> Option<(f32, f32, f32, f32)> {
        let anim = self.ripples.get(key)?.clone();
        let elapsed = now.saturating_duration_since(anim.start);
        let end_radius = ripple_end_radius(anim.press_x, anim.press_y, width, height);
        let progress = (elapsed.as_secs_f32() / DURATION_RIPPLE.as_secs_f32()).clamp(0.0, 1.0);
        let eased = ease_value(Ease::Curve(&CURVE_STANDARD), progress);
        let radius = end_radius * eased;
        let mut fade_start = anim.fade_start;
        if fade_start.is_none() && !pressed && (elapsed >= DURATION_RIPPLE || radius > end_radius * 0.99)
        {
            fade_start = Some(now);
            if let Some(entry) = self.ripples.get_mut(key) {
                entry.fade_start = fade_start;
            }
        }
        let alpha = if let Some(start) = fade_start {
            let fade_elapsed = now.saturating_duration_since(start);
            if fade_elapsed >= DURATION_SLOW_EFFECTS {
                self.ripples.remove(key);
                return None;
            }
            let fp = fade_elapsed.as_secs_f32() / DURATION_SLOW_EFFECTS.as_secs_f32();
            let fe = ease_value(Ease::Curve(&CURVE_SLOW_EFFECTS), fp);
            0.1 * (1.0 - fe)
        } else {
            0.1
        };
        Some((anim.press_x, anim.press_y, radius, alpha))
    }

    fn slider_anim_update(
        &mut self,
        key: &str,
        target: f32,
        now: Instant,
        duration: Duration,
        ease: Ease,
    ) -> f32 {
        if let Some(anim) = self.slider_anims.get(key) {
            if (anim.to - target).abs() > 0.0001 {
                let from = anim.eval(now);
                self.slider_anims.insert(
                    key.to_string(),
                    ScalarAnim::new(from, target, now, duration, ease),
                );
                return from;
            }
            return anim.eval(now);
        }
        self.slider_anims.insert(
            key.to_string(),
            ScalarAnim::new(target, target, now, duration, ease),
        );
        target
    }

    fn start_slider_wave(&mut self, key: &str, now: Instant) {
        self.slider_waves.insert(
            key.to_string(),
            SliderWaveAnim {
                started: now,
                released: None,
            },
        );
    }

    fn pulse_slider_wave(&mut self, key: &str, now: Instant) {
        self.slider_waves.insert(
            key.to_string(),
            SliderWaveAnim {
                started: now,
                released: Some(now),
            },
        );
    }

    fn release_slider_wave(&mut self, key: &str, now: Instant) {
        if let Some(wave) = self.slider_waves.get_mut(key) {
            wave.released = Some(now);
        } else {
            self.slider_waves.insert(
                key.to_string(),
                SliderWaveAnim {
                    started: now,
                    released: Some(now),
                },
            );
        }
    }

    fn slider_wave(&mut self, key: &str, now: Instant) -> (f32, f32) {
        let Some(wave) = self.slider_waves.get(key).cloned() else {
            return (0.0, 0.0);
        };
        let elapsed = now.saturating_duration_since(wave.started);
        let in_progress =
            (elapsed.as_secs_f32() / DURATION_SLIDER_WAVE_IN.as_secs_f32()).clamp(0.0, 1.0);
        let mut amount = 1.0 - (1.0 - in_progress).powi(3);
        if let Some(released) = wave.released {
            let since = now.saturating_duration_since(released);
            if since >= DURATION_SLIDER_WAVE_HOLD {
                let out = (since.saturating_sub(DURATION_SLIDER_WAVE_HOLD).as_secs_f32()
                    / DURATION_SLIDER_WAVE_OUT.as_secs_f32())
                .clamp(0.0, 1.0);
                if out >= 1.0 {
                    self.slider_waves.remove(key);
                    return (0.0, 0.0);
                }
                amount = amount.min((1.0 - out).powi(3));
            }
        }
        let phase = (elapsed.as_secs_f32() / DURATION_SLIDER_WAVE_CYCLE.as_secs_f32()) % 1.0;
        (amount, phase)
    }

    pub fn begin_slider_drag(&mut self, id: ControlSlider, value: f32, now: Instant) {
        if let Some(previous) = self.slider_dragging.take() {
            let previous_key = slider_key(previous);
            if matches!(previous, ControlSlider::Volume | ControlSlider::Mic) {
                self.release_slider_wave(&previous_key, now);
            }
        }
        let key = slider_key(id);
        self.slider_held.remove(&key);
        self.slider_dragging = Some(id);
        self.slider_drag_value = value.clamp(0.0, 1.0);
        if matches!(id, ControlSlider::Volume | ControlSlider::Mic) {
            self.start_slider_wave(&key, now);
        }
    }

    pub fn update_slider_drag(&mut self, value: f32) {
        self.slider_drag_value = value.clamp(0.0, 1.0);
    }

    pub fn end_slider_drag(&mut self, id: ControlSlider, target: f32, now: Instant) {
        let key = slider_key(id);
        let value = self.slider_drag_value.clamp(0.0, 1.0);
        if (target.clamp(0.0, 1.0) - value).abs() > 0.01 {
            self.slider_held
                .insert(key.clone(), (value, now + Duration::from_millis(2500)));
        } else {
            self.slider_held.remove(&key);
        }
        if self.slider_dragging == Some(id) {
            self.slider_dragging = None;
        }
        if matches!(id, ControlSlider::Volume | ControlSlider::Mic) {
            self.release_slider_wave(&key, now);
        }
    }

    pub fn cancel_slider_drag(&mut self, now: Instant) {
        let Some(id) = self.slider_dragging.take() else {
            return;
        };
        let key = slider_key(id);
        self.slider_held.remove(&key);
        if matches!(id, ControlSlider::Volume | ControlSlider::Mic) {
            self.release_slider_wave(&key, now);
        }
    }

    pub fn wheel_slider(&mut self, id: ControlSlider, next: f32, now: Instant) {
        let key = slider_key(id);
        let next = next.clamp(0.0, 1.0);
        self.slider_held
            .insert(key.clone(), (next, now + Duration::from_millis(2500)));
        if matches!(id, ControlSlider::Volume | ControlSlider::Mic) {
            self.pulse_slider_wave(&key, now);
        }
    }

    pub fn slider_values(
        &mut self,
        id: ControlSlider,
        target: f32,
        now: Instant,
        wavy: bool,
    ) -> (f32, f32) {
        let key = slider_key(id);
        let target = if target.is_finite() {
            target.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if let Some((_, until)) = self.slider_held.get(&key).copied() {
            if now >= until {
                self.slider_held.remove(&key);
            }
        }
        if let Some((held, _)) = self.slider_held.get(&key).copied() {
            if (target - held).abs() <= 0.01 {
                self.slider_held.remove(&key);
            }
        }
        let dragging = self.slider_dragging == Some(id);
        let shown = if dragging {
            self.slider_drag_value.clamp(0.0, 1.0)
        } else if let Some((held, _)) = self.slider_held.get(&key).copied() {
            held.clamp(0.0, 1.0)
        } else {
            target
        };
        if dragging {
            self.slider_anims.insert(
                key.clone(),
                ScalarAnim::new(shown, shown, now, Duration::ZERO, Ease::OutCubic),
            );
            self.slider_shown.insert(key, shown);
            return (shown, shown);
        }
        let previous = self.slider_shown.insert(key.clone(), shown);
        let visual = self.slider_anim_update(
            &key,
            shown,
            now,
            DURATION_DEFAULT_SPATIAL,
            Ease::Curve(&CURVE_DEFAULT_SPATIAL),
        );
        if wavy {
            if let Some(prev) = previous {
                if (prev - shown).abs() > 0.0005 {
                    self.pulse_slider_wave(&key, now);
                }
            }
        }
        (shown, visual)
    }

    fn panel_anim_update(
        &mut self,
        key: &str,
        target_height: f32,
        target_opacity: f32,
        now: Instant,
        duration: Duration,
        ease: Ease,
    ) -> (f32, f32) {
        if !self.panel_anims.contains_key(key) {
            self.panel_anims.insert(
                key.to_string(),
                PanelAnim {
                    height: ScalarAnim::new(0.0, 0.0, now, duration, ease),
                    opacity: ScalarAnim::new(0.0, 0.0, now, duration, ease),
                },
            );
        }
        let entry = self.panel_anims.get_mut(key).unwrap();
        if (entry.height.to - target_height).abs() > 0.0001 {
            let from = entry.height.eval(now);
            entry.height = ScalarAnim::new(from, target_height, now, duration, ease);
        }
        if (entry.opacity.to - target_opacity).abs() > 0.0001 {
            let from = entry.opacity.eval(now);
            entry.opacity = ScalarAnim::new(from, target_opacity, now, duration, ease);
        }
        (entry.height.eval(now), entry.opacity.eval(now))
    }

    pub fn panel_opacity(&self, key: &str, now: Instant) -> f32 {
        self.panel_anims
            .get(key)
            .map(|anim| anim.opacity.eval(now))
            .unwrap_or(1.0)
    }

    pub(crate) fn update_connecting(&mut self, current: &str, now: Instant) -> usize {
        if current.is_empty() {
            self.connecting_ssid.clear();
            self.connecting_step = 0;
            self.connecting_since = now;
            return 0;
        }
        if self.connecting_ssid != current {
            self.connecting_ssid = current.to_string();
            self.connecting_since = now;
            self.connecting_step = 0;
        }
        let elapsed = now.saturating_duration_since(self.connecting_since).as_millis() as u64;
        self.connecting_step = ((elapsed / 250) % 5) as usize;
        self.connecting_step
    }

    pub fn connecting_redraw_needed(&self, daemon: &DaemonState, now: Instant) -> bool {
        if daemon.net_connecting != self.connecting_ssid {
            return true;
        }
        if self.connecting_ssid.is_empty() {
            return false;
        }
        let elapsed = now.saturating_duration_since(self.connecting_since).as_millis() as u64;
        ((elapsed / 250) % 5) as usize != self.connecting_step
    }

    pub fn connecting_next_step_delay(&self, now: Instant) -> Option<Duration> {
        if self.connecting_ssid.is_empty() {
            return None;
        }
        let elapsed = now.saturating_duration_since(self.connecting_since).as_millis() as u64;
        let remaining = 250 - (elapsed % 250);
        Some(Duration::from_millis(remaining.max(1)))
    }

    fn update_tile_transitions(
        &mut self,
        daemon: &DaemonState,
        layout: &ControlLayout,
        now: Instant,
    ) {
        let old_snapshots = std::mem::take(&mut self.tile_snapshots);
        let old_seen = std::mem::take(&mut self.seen_tiles);
        let initial_seed = !self.tile_seeded;
        self.tile_seeded = true;
        let grid_origin = layout.grid_top.map(|top| layout.margin + top);
        let previous_grid_origin = self.tile_grid_origin;
        self.tile_grid_origin = grid_origin;
        let mut next_snapshots = HashMap::new();
        let mut next_seen = HashSet::new();
        for tile in &self.tiles {
            if tile_slots(tile).is_empty() {
                continue;
            }
            let Some(mut rect) = layout.tile_rect(tile) else {
                continue;
            };
            rect.y += layout.scroll;
            let presentation = tile_presentation(tile.id, daemon);
            let mut snapshot = TileSnapshot {
                tile: tile.clone(),
                rect,
                label: presentation.label.to_string(),
                icon: presentation.icon,
                checked: presentation.checked,
                interactive: presentation.interactive,
                move_anim: None,
            };
            let was_seen = old_seen.contains(&tile.id);
            if was_seen {
                if let Some(previous) = old_snapshots.get(&tile.id) {
                    let grid_shift = match (previous_grid_origin, grid_origin) {
                        (Some(previous_origin), Some(origin)) => {
                            let shift = origin - previous_origin;
                            shift.abs() > 0.001
                                && (previous.rect.x - snapshot.rect.x).abs() <= 0.001
                                && ((snapshot.rect.y - previous.rect.y) - shift).abs() <= 0.5
                        }
                        _ => false,
                    };
                    if !grid_shift {
                        if let Some(anim) = previous.move_anim.as_ref() {
                            if now.saturating_duration_since(anim.start) < DURATION_FAST_SPATIAL {
                                snapshot.move_anim = Some(anim.clone());
                            }
                        }
                        if !rect_close(previous.rect, snapshot.rect) {
                            snapshot.move_anim = Some(TileMove {
                                from: snapshot_visual_rect(previous, now),
                                start: now,
                            });
                        }
                    }
                }
            } else {
                if !initial_seed {
                    self.tile_enter.insert(tile.id, now);
                }
                self.exiting_tiles
                    .retain(|exit| exit.snapshot.tile.id != tile.id);
            }
            next_seen.insert(tile.id);
            next_snapshots.insert(tile.id, snapshot);
        }
        for (id, old) in old_snapshots {
            if next_seen.contains(&id) {
                continue;
            }
            if old_seen.contains(&id) {
                self.exiting_tiles.push(ExitingTile {
                    snapshot: old,
                    start: now,
                });
            }
        }
        self.tile_enter.retain(|id, start| {
            next_seen.contains(id)
                && now.saturating_duration_since(*start) < DURATION_FAST_SPATIAL
        });
        self.exiting_tiles.retain(|exit| {
            now.saturating_duration_since(exit.start) < DURATION_FAST_SPATIAL
        });
        self.tile_snapshots = next_snapshots;
        self.seen_tiles = next_seen;
    }

    pub fn animating(&self, now: Instant) -> bool {
        for anim in self.slider_anims.values() {
            if anim.active(now) {
                return true;
            }
        }
        let dragging_key = self.slider_dragging.map(slider_key);
        for (key, wave) in &self.slider_waves {
            match wave.released {
                Some(released) => {
                    let total = DURATION_SLIDER_WAVE_HOLD + DURATION_SLIDER_WAVE_OUT;
                    if now.saturating_duration_since(released) >= total {
                        continue;
                    }
                }
                None if dragging_key.as_deref() != Some(key.as_str()) => continue,
                None => {}
            }
            return true;
        }
        for ripple in self.ripples.values() {
            if let Some(start) = ripple.fade_start {
                if now.saturating_duration_since(start) < DURATION_SLOW_EFFECTS {
                    return true;
                }
            } else if now.saturating_duration_since(ripple.start) < DURATION_RIPPLE {
                return true;
            }
        }
        for anim in self.color_anims.values() {
            if anim.active(now) {
                return true;
            }
        }
        for anim in self.scalar_anims.values() {
            if anim.active(now) {
                return true;
            }
        }
        for panel in self.panel_anims.values() {
            if panel.height.active(now) || panel.opacity.active(now) {
                return true;
            }
        }
        if let Some(grid) = &self.grid_anim {
            if grid.active(now) {
                return true;
            }
        }
        for snapshot in self.tile_snapshots.values() {
            if let Some(anim) = &snapshot.move_anim {
                if now.saturating_duration_since(anim.start) < DURATION_FAST_SPATIAL
                    && !rect_close(anim.from, snapshot.rect)
                {
                    return true;
                }
            }
        }
        for start in self.tile_enter.values() {
            if now.saturating_duration_since(*start) < DURATION_FAST_SPATIAL {
                return true;
            }
        }
        for exit in &self.exiting_tiles {
            if now.saturating_duration_since(exit.start) < DURATION_FAST_SPATIAL {
                return true;
            }
        }
        false
    }

    pub fn connecting_animating(&self, daemon: &DaemonState) -> bool {
        !daemon.net_connecting.is_empty()
    }

    #[cfg(test)]
    pub fn prepare_layout(
        &mut self,
        daemon: &DaemonState,
        screen_height: f32,
        dpr: f32,
        now: Instant,
    ) -> ControlLayout {
        self.prepare_layout_with_max_height(daemon, screen_height, dpr, None, now)
    }

    pub fn prepare_layout_with_max_height(
        &mut self,
        daemon: &DaemonState,
        screen_height: f32,
        dpr: f32,
        max_card_height: Option<f32>,
        now: Instant,
    ) -> ControlLayout {
        let base = self.layout_with_max_height(daemon, screen_height, dpr, max_card_height);
        let app_target = if base.app_shown {
            base.app_height
        } else {
            0.0
        };
        let app_op = if base.app_shown { 1.0 } else { 0.0 };
        let (app_h, _) = self.panel_anim_update(
            "app",
            app_target,
            app_op,
            now,
            DURATION_PANEL_HEIGHT,
            Ease::OutCubic,
        );
        let unused_target = if base.unused_shown {
            base.unused_height
        } else {
            0.0
        };
        let unused_op = if base.unused_shown { 1.0 } else { 0.0 };
        let (unused_h, _) = self.panel_anim_update(
            "unused",
            unused_target,
            unused_op,
            now,
            DURATION_PANEL_HEIGHT,
            Ease::OutCubic,
        );
        let net_target = if base.net_shown {
            base.net_height
        } else {
            0.0
        };
        let net_op = if base.net_shown { 1.0 } else { 0.0 };
        let (net_h, _) = self.panel_anim_update(
            "net",
            net_target,
            net_op,
            now,
            DURATION_NET_PANEL,
            Ease::Curve(&CURVE_STANDARD),
        );
        let grid_target = if base.grid_shown { base.grid_height } else { 0.0 };
        let grid_h = if let Some(anim) = &self.grid_anim {
            if (anim.to - grid_target).abs() > 0.0001 {
                let from = anim.eval(now);
                Some(ScalarAnim::new(
                    from,
                    grid_target,
                    now,
                    DURATION_PANEL_HEIGHT,
                    Ease::OutCubic,
                ))
            } else {
                Some(anim.clone())
            }
        } else {
            Some(ScalarAnim::new(
                grid_target,
                grid_target,
                now,
                DURATION_PANEL_HEIGHT,
                Ease::OutCubic,
            ))
        };
        self.grid_anim = grid_h;
        let grid_value = self
            .grid_anim
            .as_ref()
            .map(|anim| anim.eval(now))
            .unwrap_or(grid_target);
        let mut params = self.layout_params_with_max_height(screen_height, dpr, max_card_height);
        params.app_height = Some(app_h);
        params.unused_height = Some(unused_h);
        params.net_height = Some(net_h);
        params.grid_height = Some(grid_value);
        let layout = ControlLayout::build(daemon, &self.tiles, &params);
        self.scroll = layout.scroll;
        self.net_scroll = layout.net_scroll;
        layout
    }

    #[cfg(test)]
    pub fn layout_params(&self, screen_height: f32, dpr: f32) -> LayoutParams {
        self.layout_params_with_max_height(screen_height, dpr, None)
    }

    pub fn layout_params_with_max_height(
        &self,
        screen_height: f32,
        dpr: f32,
        max_card_height: Option<f32>,
    ) -> LayoutParams {
        let (drag_dx, drag_dy) = self.drag_offset();
        LayoutParams {
            screen_height,
            dpr,
            max_card_height,
            scroll: self.scroll,
            editing: self.editing,
            volume_expanded: self.volume_expanded,
            net_expanded: self.net_expanded,
            password_for: self.password_for.clone(),
            drag_tile: self.drag_tile,
            drag_target_slot: self.drag_target_slot,
            drag_dx,
            drag_dy,
            net_scroll: self.net_scroll,
            app_height: None,
            unused_height: None,
            net_height: None,
            grid_height: None,
        }
    }

    pub fn layout(
        &self,
        daemon: &DaemonState,
        screen_height: f32,
        dpr: f32,
    ) -> ControlLayout {
        self.layout_with_max_height(daemon, screen_height, dpr, None)
    }

    pub fn layout_with_max_height(
        &self,
        daemon: &DaemonState,
        screen_height: f32,
        dpr: f32,
        max_card_height: Option<f32>,
    ) -> ControlLayout {
        let params = self.layout_params_with_max_height(screen_height, dpr, max_card_height);
        ControlLayout::build(daemon, &self.tiles, &params)
    }
}

#[derive(Clone, Debug)]
pub struct LayoutParams {
    pub screen_height: f32,
    pub dpr: f32,
    pub max_card_height: Option<f32>,
    pub scroll: f32,
    pub editing: bool,
    pub volume_expanded: bool,
    pub net_expanded: bool,
    pub password_for: String,
    pub drag_tile: Option<TileId>,
    pub drag_target_slot: i64,
    pub drag_dx: f32,
    pub drag_dy: f32,
    pub net_scroll: f32,
    pub app_height: Option<f32>,
    pub unused_height: Option<f32>,
    pub net_height: Option<f32>,
    pub grid_height: Option<f32>,
}

impl Default for LayoutParams {
    fn default() -> Self {
        LayoutParams {
            screen_height: 900.0,
            dpr: 1.0,
            max_card_height: None,
            scroll: 0.0,
            editing: false,
            volume_expanded: false,
            net_expanded: false,
            password_for: String::new(),
            drag_tile: None,
            drag_target_slot: -1,
            drag_dx: 0.0,
            drag_dy: 0.0,
            net_scroll: 0.0,
            app_height: None,
            unused_height: None,
            net_height: None,
            grid_height: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Rect { x, y, w, h }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeaderButton {
    Settings,
    Edit,
    Power,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ControlHit {
    Header(HeaderButton),
    VolumeMute,
    VolumeExpand,
    MicMute,
    Slider(ControlSlider),
    StreamMute(i64),
    TileCircle(TileId),
    TileBody(TileId),
    TileRemove(TileId),
    TileResize(TileId),
    TileDrag(TileId),
    UnusedTile(TileId),
    NetworkBackdrop,
    NetworkPanel,
    NetworkClose,
    NetworkRefresh,
    EthernetToggle(String),
    NetworkRow(String),
    NetworkForget(String),
    NetworkDisconnect(String),
    PasswordInput,
    PasswordCancel,
    PasswordConnect,
}

#[derive(Clone, Debug)]
struct SliderBox {
    rect: Rect,
    id: ControlSlider,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct ControlLayout {
    hits: Vec<(f32, f32, f32, f32, ControlHit)>,
    sliders: Vec<SliderBox>,
    net_plan: Option<NetPlan>,
    pub card_width: f32,
    pub card_height: f32,
    pub margin: f32,
    pub content_x: f32,
    pub content_y: f32,
    pub content_width: f32,
    pub viewport_height: f32,
    pub content_height: f32,
    pub scroll: f32,
    pub max_scroll: f32,
    pub tile_slot_size: f32,
    pub tile_step: f32,
    pub grid_x: f32,
    pub grid_y: f32,
    pub grid_top: Option<f32>,
    pub grid_height: f32,
    pub empty_slots: Vec<usize>,
    pub drag_target_rect: Option<Rect>,
    pub app_shown: bool,
    pub app_y: Option<f32>,
    pub app_height: f32,
    pub mic_y: f32,
    pub brightness_y: Option<f32>,
    pub unused_shown: bool,
    pub unused_y: Option<f32>,
    pub unused_height: f32,
    pub net_shown: bool,
    pub net_y: Option<f32>,
    pub net_height: f32,
    pub net_rect: Option<Rect>,
    pub net_origin: Option<Rect>,
    pub grid_shown: bool,
    pub net_scroll: f32,
    pub net_list_rect: Option<Rect>,
    pub net_list_content_height: f32,
    pub net_max_scroll: f32,
    pub volume_y: f32,
}

struct HitCollector {
    margin: f32,
    scroll: f32,
    content_width: f32,
    view_y0: f32,
    view_y1: f32,
    hits: Vec<(f32, f32, f32, f32, ControlHit)>,
    sliders: Vec<SliderBox>,
}

impl HitCollector {
    fn screen_rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(self.margin + x, self.margin + y - self.scroll, w, h)
    }

    fn push_clipped(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        clip_y: Option<(f32, f32)>,
        hit: ControlHit,
    ) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let mut y0 = y.max(self.view_y0);
        let mut y1 = (y + h).min(self.view_y1);
        if let Some((clip0, clip1)) = clip_y {
            y0 = y0.max(clip0);
            y1 = y1.min(clip1);
        }
        let x0 = x.max(0.0);
        let x1 = (x + w).min(self.content_width);
        if y1 <= y0 || x1 <= x0 {
            return;
        }
        self.hits.push((
            self.margin + x0,
            self.margin + y0 - self.scroll,
            x1 - x0,
            y1 - y0,
            hit,
        ));
    }

    fn push(&mut self, x: f32, y: f32, w: f32, h: f32, hit: ControlHit) {
        self.push_clipped(x, y, w, h, None, hit);
    }

    fn push_card_clipped(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        clip: Option<Rect>,
        hit: ControlHit,
    ) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let mut x0 = x;
        let mut y0 = y;
        let mut x1 = x + w;
        let mut y1 = y + h;
        if let Some(clip) = clip {
            x0 = x0.max(clip.x);
            y0 = y0.max(clip.y);
            x1 = x1.min(clip.x + clip.w);
            y1 = y1.min(clip.y + clip.h);
        }
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        self.hits.push((x0, y0, x1 - x0, y1 - y0, hit));
    }

    fn add_slider(&mut self, id: ControlSlider, x: f32, y: f32, w: f32, h: f32) {
        self.add_slider_clipped(id, x, y, w, h, None);
    }

    fn add_slider_clipped(
        &mut self,
        id: ControlSlider,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        clip_y: Option<(f32, f32)>,
    ) {
        let rect = self.screen_rect(x, y, w, h);
        self.sliders.push(SliderBox { rect, id });
        self.push_clipped(x, y, w, h, clip_y, ControlHit::Slider(id));
    }
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
struct NetPlan {
    card_h: f32,
    header_y: f32,
    eth_label_y: f32,
    eth_row_ys: Vec<f32>,
    eth_empty_y: Option<f32>,
    prompt_y: Option<f32>,
    list_y: Option<f32>,
    list_h: f32,
    list_content_height: f32,
    empty_y: Option<f32>,
}

fn plan_network(daemon: &DaemonState, password_for: &str) -> NetPlan {
    let mut cursor = 10.0;
    let header_y = cursor;
    cursor += 26.0;
    let mut prompt_y = None;
    if !password_for.is_empty() && daemon.net_wifi_present {
        cursor += 6.0;
        prompt_y = Some(cursor);
        cursor += 14.0 + 6.0 + 30.0 + 6.0 + 28.0;
    }
    let mut list_y = None;
    let mut list_h = 0.0;
    let mut list_content_height = 0.0;
    let mut empty_y = None;
    if daemon.net_wifi_present && !daemon.net_networks.is_empty() {
        cursor += 6.0;
        list_y = Some(cursor);
        let count = daemon.net_networks.len() as f32;
        list_content_height = count * 28.0 + (count - 1.0).max(0.0) * 2.0;
        list_h = list_content_height.min(150.0);
        cursor += list_h;
    } else {
        cursor += 6.0;
        empty_y = Some(cursor);
        cursor += LABEL_HEIGHTS;
    }
    cursor += 6.0;
    let eth_label_y = cursor;
    cursor += LABEL_HEIGHTS;
    let mut eth_row_ys = Vec::new();
    let eth_count = daemon
        .net_eth
        .iter()
        .filter(|device| eth_connected(&device.state))
        .count();
    let mut eth_empty_y = None;
    if eth_count > 0 {
        for _ in 0..eth_count {
            cursor += 6.0;
            eth_row_ys.push(cursor);
            cursor += 34.0;
        }
    } else {
        cursor += 6.0;
        eth_empty_y = Some(cursor);
        cursor += LABEL_HEIGHTS;
    }
    let card_h = cursor + 10.0;
    NetPlan {
        card_h,
        header_y,
        eth_label_y,
        eth_row_ys,
        eth_empty_y,
        prompt_y,
        list_y,
        list_h,
        list_content_height,
        empty_y,
    }
}

impl ControlLayout {
    pub fn build(daemon: &DaemonState, tiles: &[Tile], params: &LayoutParams) -> ControlLayout {
        let dpr = if params.dpr > 0.0 { params.dpr } else { 1.0 };
        let card_width = snap(CARD_WIDTH, dpr);
        let margin = snap(16.0, dpr);
        let content_width = (card_width - 2.0 * margin).max(0.0);
        let slot_size = ((content_width - (TILE_COLUMNS as f32 - 1.0) * TILE_GAP)
            / TILE_COLUMNS as f32)
            .max(0.0);
        let tile_step = slot_size + TILE_GAP;
        let has_streams = !daemon.audio.streams.is_empty();
        let grid_shown = !tiles.is_empty();
        let mut max_row: i64 = -1;
        for tile in tiles {
            for slot in tile_slots(tile) {
                let row = (slot / TILE_COLUMNS) as i64;
                if row > max_row {
                    max_row = row;
                }
            }
        }
        let mut rows = max_row + 1;
        if params.editing {
            rows += 1;
        }
        if params.drag_tile.is_some() && params.drag_target_slot >= 0 {
            let target_row = params.drag_target_slot / TILE_COLUMNS as i64 + 1;
            if target_row > rows {
                rows = target_row;
            }
        }
        let grid_rows = rows.max(1) as usize;
        let grid_height =
            grid_rows as f32 * slot_size + (grid_rows as f32 - 1.0).max(0.0) * TILE_GAP;
        let occupied: HashSet<usize> = tiles.iter().flat_map(tile_slots).collect();
        let empty_rows = grid_rows + if params.editing { 0 } else { 1 };
        let empty_slots: Vec<usize> = (0..empty_rows * TILE_COLUMNS)
            .filter(|slot| !occupied.contains(slot))
            .collect();
        let unused = unused_tile_ids(tiles);
        let unused_shown = params.editing && !unused.is_empty();
        let unused_rows = if unused_shown {
            (unused.len() + TILE_COLUMNS - 1) / TILE_COLUMNS
        } else {
            0
        };
        let unused_item_h = slot_size + 18.0;
        let unused_h = if unused_rows > 0 {
            unused_rows as f32 * unused_item_h
                + (unused_rows as f32 - 1.0).max(0.0) * TILE_GAP
        } else {
            0.0
        };
        let app_shown = params.volume_expanded && has_streams && !params.editing;
        let app_inner_h = if app_shown {
            LABEL_HEIGHTS + daemon.audio.streams.len() as f32 * (8.0 + 42.0)
        } else {
            0.0
        };
        let app_card_h = if app_shown { app_inner_h + 20.0 } else { 0.0 };
        let app_used_h = if app_shown {
            params.app_height.unwrap_or(app_card_h)
        } else {
            params.app_height.unwrap_or(0.0)
        };
        let app_active = app_shown || app_used_h > 0.5;
        let unused_used_h = if unused_shown {
            params.unused_height.unwrap_or(unused_h)
        } else {
            params.unused_height.unwrap_or(0.0)
        };
        let unused_active = unused_shown || unused_used_h > 0.5;
        let net_shown = params.net_expanded && !params.editing;
        let net_override = params.net_height.unwrap_or(0.0);
        let net_active = net_shown || net_override > 0.5;
        let mut cursor = 0.0_f32;
        let header_y = cursor;
        cursor += 30.0;
        let volume_y = cursor + 10.0;
        cursor = volume_y + 36.0;
        let app_y = if app_active {
            let y = cursor + 10.0;
            cursor = y + app_used_h;
            Some(y)
        } else {
            None
        };
        let mic_y = cursor + 10.0;
        cursor = mic_y + 36.0;
        let brightness_y = if daemon.brightness_available {
            let y = cursor + 10.0;
            cursor = y + 36.0;
            Some(y)
        } else {
            None
        };
        let grid_used_h = if grid_shown {
            params.grid_height.unwrap_or(grid_height)
        } else {
            params.grid_height.unwrap_or(0.0)
        };
        let grid_active = grid_shown || grid_used_h > 0.5;
        let grid_base_y = if grid_active {
            let y = cursor + 10.0;
            cursor = y + grid_used_h;
            Some(y)
        } else {
            None
        };
        let unused_y = if unused_active {
            let y = cursor + 10.0;
            cursor = y + unused_used_h;
            Some(y)
        } else {
            None
        };
        let mut net_plan = None;
        let mut net_used_h = 0.0;
        if net_active {
            let plan = plan_network(daemon, &params.password_for);
            net_used_h = if net_shown {
                params.net_height.unwrap_or(plan.card_h)
            } else {
                net_override
            };
            net_plan = Some(plan);
        }
        let net_list_content_height = net_plan
            .as_ref()
            .map(|plan| plan.list_content_height)
            .unwrap_or(0.0);
        let (net_scroll, net_max_scroll) = match &net_plan {
            Some(plan) => {
                let max = (plan.list_content_height - plan.list_h).max(0.0);
                (params.net_scroll.clamp(0.0, max), max)
            }
            None => (0.0, 0.0),
        };
        let content_height = cursor;
        let screen_height = if params.screen_height > 0.0 {
            params.screen_height
        } else {
            900.0
        };
        let max_card_height = params
            .max_card_height
            .unwrap_or_else(|| 320.0_f32.max(640.0_f32.min(screen_height - 80.0)));
        let base_card_height = snap((content_height + 32.0).min(max_card_height), dpr);
        let (card_height, net_rect) = if let Some(plan) = &net_plan {
            let target_card_height = snap(
                (content_height + 32.0)
                    .max(plan.card_h + 2.0 * margin)
                    .min(max_card_height),
                dpr,
            );
            let current_card_height = snap(
                (content_height + 32.0)
                    .max(2.0 * margin + net_used_h)
                    .min(max_card_height),
                dpr,
            );
            let panel_h = (target_card_height - 2.0 * margin).max(0.0);
            (
                current_card_height,
                Some(Rect::new(margin, margin, content_width, panel_h)),
            )
        } else {
            (base_card_height, None)
        };
        let viewport_height = (card_height - 2.0 * margin).max(0.0);
        let max_scroll = (content_height - viewport_height).max(0.0);
        let scroll = params.scroll.clamp(0.0, max_scroll);
        let mut collector = HitCollector {
            margin,
            scroll,
            content_width,
            view_y0: scroll,
            view_y1: scroll + viewport_height,
            hits: Vec::new(),
            sliders: Vec::new(),
        };
        collector.push(0.0, header_y, 30.0, 30.0, ControlHit::Header(HeaderButton::Settings));
        collector.push(34.0, header_y, 30.0, 30.0, ControlHit::Header(HeaderButton::Edit));
        collector.push(
            (content_width - 30.0).max(0.0),
            header_y,
            30.0,
            30.0,
            ControlHit::Header(HeaderButton::Power),
        );
        let slider_x = 36.0 + 10.0;
        let text_width = 40.0;
        let base_slider_width = (content_width - 36.0 - 10.0 - 10.0 - text_width).max(0.0);
        let trailing = if has_streams { 30.0 } else { 0.0 };
        let extra_gap = if has_streams { 10.0 } else { 0.0 };
        let text_x = content_width - trailing - extra_gap - text_width;
        let slider_width = (text_x - 10.0 - slider_x).max(0.0);
        collector.push(0.0, volume_y, 36.0, 36.0, ControlHit::VolumeMute);
        if has_streams {
            collector.push(
                (content_width - 30.0).max(0.0),
                volume_y + 3.0,
                30.0,
                30.0,
                ControlHit::VolumeExpand,
            );
        }
        collector.add_slider(ControlSlider::Volume, slider_x, volume_y, slider_width, 36.0);
        collector.push(0.0, mic_y, 36.0, 36.0, ControlHit::MicMute);
        collector.add_slider(ControlSlider::Mic, slider_x, mic_y, slider_width, 36.0);
        if let Some(y) = brightness_y {
            collector.add_slider(ControlSlider::Brightness, slider_x, y, base_slider_width, 36.0);
        }
        if let Some(y) = app_y {
            let inner_x = 10.0;
            let inner_width = (content_width - 20.0).max(0.0);
            let row_start = y + 10.0 + LABEL_HEIGHTS + 8.0;
            let app_clip = Some((y, y + app_used_h));
            for (index, stream) in daemon.audio.streams.iter().enumerate() {
                let row_y = row_start + index as f32 * (42.0 + 8.0);
                collector.push_clipped(
                    inner_x,
                    row_y + 4.0,
                    34.0,
                    34.0,
                    app_clip,
                    ControlHit::StreamMute(stream.id),
                );
                let middle_x = inner_x + 34.0 + 10.0;
                let middle_width = (inner_width - 94.0).max(0.0);
                collector.add_slider_clipped(
                    ControlSlider::Stream(stream.id),
                    middle_x,
                    row_y + 14.0,
                    middle_width,
                    28.0,
                    app_clip,
                );
            }
        }
        let grid_screen_x = margin;
        let grid_screen_y = if let Some(y) = grid_base_y {
            margin + y - scroll
        } else {
            0.0
        };
        if let Some(grid_top) = grid_base_y {
            for tile in tiles {
                let slots = tile_slots(tile);
                if slots.is_empty() {
                    continue;
                }
                let span = clamped_span(tile.span);
                let mut x = slot_col(tile.slot) as f32 * tile_step;
                let mut y = grid_top + slot_row(tile.slot) as f32 * tile_step;
                let width = if span == 2 {
                    slot_size * 2.0 + TILE_GAP
                } else {
                    slot_size
                };
                let height = slot_size;
                let dragging = params.drag_tile == Some(tile.id);
                if dragging {
                    x += params.drag_dx;
                    y += params.drag_dy;
                }
                if params.editing {
                    collector.push(x, y, width, height, ControlHit::TileDrag(tile.id));
                    if !dragging {
                        collector.push(x, y, 22.0, 22.0, ControlHit::TileRemove(tile.id));
                        collector.push(
                            x + width - 22.0,
                            y + height - 22.0,
                            22.0,
                            22.0,
                            ControlHit::TileResize(tile.id),
                        );
                    }
                } else if tile_interactive(tile.id, daemon) {
                    collector.push(x, y, width, height, ControlHit::TileBody(tile.id));
                    if span == 2 {
                        let circle_size = 44.0_f32.min(height - 20.0).max(0.0);
                        if circle_size > 0.0 {
                            collector.push(
                                x + 8.0,
                                y + (height - circle_size) / 2.0,
                                circle_size,
                                circle_size,
                                ControlHit::TileCircle(tile.id),
                            );
                        }
                    }
                }
            }
        }
        let mut drag_target_rect = None;
        if let (Some(id), Some(grid_top)) = (params.drag_tile, grid_base_y) {
            if params.drag_target_slot >= 0 {
                let span = tile_span(tiles, id);
                let col = (params.drag_target_slot as usize) % TILE_COLUMNS;
                let row = (params.drag_target_slot as usize) / TILE_COLUMNS;
                if col + span as usize <= TILE_COLUMNS {
                    let width = if span == 2 {
                        slot_size * 2.0 + TILE_GAP
                    } else {
                        slot_size
                    };
                    drag_target_rect = Some(Rect::new(
                        margin + col as f32 * tile_step,
                        margin + grid_top + row as f32 * tile_step - scroll,
                        width,
                        slot_size,
                    ));
                }
            }
        }
        if let Some(unused_top) = unused_y {
            let unused_clip = Some((unused_top, unused_top + unused_used_h));
            for (index, id) in unused.iter().enumerate() {
                let col = index % TILE_COLUMNS;
                let row = index / TILE_COLUMNS;
                let x = col as f32 * tile_step;
                let y = unused_top + row as f32 * (unused_item_h + TILE_GAP);
                collector.push_clipped(
                    x,
                    y,
                    slot_size,
                    slot_size,
                    unused_clip,
                    ControlHit::UnusedTile(*id),
                );
            }
        }
        let mut net_list_rect = None;
        if let Some(plan) = &net_plan {
            let panel = net_rect.unwrap_or(Rect::new(
                margin,
                margin,
                content_width,
                (card_height - 2.0 * margin).max(0.0),
            ));
            collector.hits.push((
                0.0,
                0.0,
                card_width,
                card_height.max(0.0),
                ControlHit::NetworkBackdrop,
            ));
            collector.hits.push((
                panel.x,
                panel.y,
                panel.w,
                panel.h,
                ControlHit::NetworkPanel,
            ));
            let inner_x = margin + 10.0;
            let inner_width = (content_width - 20.0).max(0.0);
            let close_x = inner_x + inner_width - 26.0;
            let header_y_abs = panel.y + plan.header_y;
            collector.push_card_clipped(
                close_x,
                header_y_abs,
                26.0,
                26.0,
                Some(panel),
                ControlHit::NetworkClose,
            );
            if daemon.net_wifi_present {
                collector.push_card_clipped(
                    close_x - 6.0 - 26.0,
                    header_y_abs,
                    26.0,
                    26.0,
                    Some(panel),
                    ControlHit::NetworkRefresh,
                );
            }
            for (index, device) in daemon
                .net_eth
                .iter()
                .filter(|device| eth_connected(&device.state))
                .enumerate()
            {
                let Some(row_top) = plan.eth_row_ys.get(index).copied() else {
                    continue;
                };
                if eth_usable(&device.state) {
                    collector.push_card_clipped(
                        inner_x + inner_width - 4.0 - 52.0,
                        panel.y + row_top + 2.0,
                        52.0,
                        30.0,
                        Some(panel),
                        ControlHit::EthernetToggle(device.name.clone()),
                    );
                }
            }
            if let Some(y) = plan.prompt_y {
                let prompt_top = panel.y + y;
                let input_y = prompt_top + LABEL_HEIGHTS + 6.0;
                collector.push_card_clipped(
                    inner_x,
                    input_y,
                    inner_width,
                    30.0,
                    Some(panel),
                    ControlHit::PasswordInput,
                );
                let buttons_y = input_y + 30.0 + 6.0;
                collector.push_card_clipped(
                    inner_x + inner_width - 148.0,
                    buttons_y,
                    64.0,
                    28.0,
                    Some(panel),
                    ControlHit::PasswordCancel,
                );
                collector.push_card_clipped(
                    inner_x + inner_width - 76.0,
                    buttons_y,
                    76.0,
                    28.0,
                    Some(panel),
                    ControlHit::PasswordConnect,
                );
            }
            if let Some(list_y) = plan.list_y {
                let list_top = panel.y + list_y;
                let list_rect = Rect::new(inner_x, list_top, inner_width, plan.list_h);
                net_list_rect = Some(list_rect);
                let clip_y0 = list_top.max(panel.y);
                let clip_y1 = (list_top + plan.list_h).min(panel.y + panel.h);
                let clip = if clip_y1 > clip_y0 {
                    Some(Rect::new(inner_x, clip_y0, inner_width, clip_y1 - clip_y0))
                } else {
                    None
                };
                for (index, network) in daemon.net_networks.iter().enumerate() {
                    let row_y = list_top + index as f32 * 30.0 - net_scroll;
                    collector.push_card_clipped(
                        inner_x,
                        row_y,
                        inner_width,
                        28.0,
                        clip,
                        ControlHit::NetworkRow(network.ssid.clone()),
                    );
                    let row = Rect::new(inner_x, row_y, inner_width, 28.0);
                    let (forget_rect, disconnect_rect) =
                        network_row_action_rects(daemon, network, row);
                    if let Some(rect) = disconnect_rect {
                        collector.push_card_clipped(
                            rect.x,
                            rect.y,
                            rect.w,
                            rect.h,
                            clip,
                            ControlHit::NetworkDisconnect(network.ssid.clone()),
                        );
                    }
                    if let Some(rect) = forget_rect {
                        collector.push_card_clipped(
                            rect.x,
                            rect.y,
                            rect.w,
                            rect.h,
                            clip,
                            ControlHit::NetworkForget(network.ssid.clone()),
                        );
                    }
                }
            }
        }
        let net_y = net_rect.map(|rect| rect.y);
        let mut layout = ControlLayout {
            hits: collector.hits,
            sliders: collector.sliders,
            net_plan,
            card_width,
            card_height,
            margin,
            content_x: margin,
            content_y: margin - scroll,
            content_width,
            viewport_height,
            content_height,
            scroll,
            max_scroll,
            tile_slot_size: slot_size,
            tile_step,
            grid_x: grid_screen_x,
            grid_y: grid_screen_y,
            grid_top: grid_base_y,
            grid_height: if grid_active { grid_used_h } else { 0.0 },
            empty_slots,
            drag_target_rect,
            app_shown,
            app_y,
            app_height: if app_active { app_used_h } else { 0.0 },
            mic_y,
            brightness_y,
            unused_shown,
            unused_y,
            unused_height: if unused_active { unused_used_h } else { 0.0 },
            net_shown,
            net_y,
            net_height: if net_active { net_used_h } else { 0.0 },
            net_rect,
            net_origin: None,
            grid_shown,
            net_scroll,
            net_list_rect,
            net_list_content_height,
            net_max_scroll,
            volume_y,
        };
        if let Some(rect) = net_rect {
            if let Some(tile) = tiles.iter().find(|tile| tile.id == TileId::Wifi) {
                if let Some(tile_rect) = layout.tile_rect(tile) {
                    layout.net_origin = Some(tile_rect);
                }
            }
            if layout.net_origin.is_none() {
                layout.net_origin = Some(rect);
            }
        }
        layout
    }

    pub fn hit_at(&self, x: f32, y: f32) -> Option<ControlHit> {
        self.hits
            .iter()
            .rev()
            .find(|(hx, hy, hw, hh, _)| x >= *hx && x < hx + hw && y >= *hy && y < hy + hh)
            .map(|(_, _, _, _, hit)| hit.clone())
    }

    pub fn hit_rect_at(&self, x: f32, y: f32) -> Option<(ControlHit, Rect)> {
        self.hits
            .iter()
            .rev()
            .find(|(hx, hy, hw, hh, _)| x >= *hx && x < hx + hw && y >= *hy && y < hy + hh)
            .map(|(hx, hy, hw, hh, hit)| (hit.clone(), Rect::new(*hx, *hy, *hw, *hh)))
    }

    pub fn slider_rect(&self, id: ControlSlider) -> Option<Rect> {
        self.sliders
            .iter()
            .find(|slider| slider.id == id)
            .map(|slider| slider.rect)
    }

    pub fn slider_fraction(&self, id: ControlSlider, x: f32) -> Option<f32> {
        let rect = self.slider_rect(id)?;
        if rect.w <= 0.0 {
            return Some(0.0);
        }
        Some(((x - rect.x) / rect.w).clamp(0.0, 1.0))
    }

    pub fn tile_rect(&self, tile: &Tile) -> Option<Rect> {
        if tile_slots(tile).is_empty() {
            return None;
        }
        let span = clamped_span(tile.span);
        let width = if span == 2 {
            self.tile_slot_size * 2.0 + TILE_GAP
        } else {
            self.tile_slot_size
        };
        Some(Rect::new(
            self.grid_x + slot_col(tile.slot) as f32 * self.tile_step,
            self.grid_y + slot_row(tile.slot) as f32 * self.tile_step,
            width,
            self.tile_slot_size,
        ))
    }

    pub fn slot_rect(&self, slot: i64, span: u8) -> Option<Rect> {
        if slot < 0 {
            return None;
        }
        let span = clamped_span(span);
        let col = slot_col(slot);
        if col + span as usize > TILE_COLUMNS {
            return None;
        }
        let width = if span == 2 {
            self.tile_slot_size * 2.0 + TILE_GAP
        } else {
            self.tile_slot_size
        };
        Some(Rect::new(
            self.grid_x + col as f32 * self.tile_step,
            self.grid_y + slot_row(slot) as f32 * self.tile_step,
            width,
            self.tile_slot_size,
        ))
    }
}

fn animated_label_color(
    state: &mut ControlCenter,
    key: &str,
    color: Color,
    now: Instant,
    opacity: f32,
) -> Color {
    let animated = state.color_anim(
        key,
        color,
        now,
        DURATION_FAST_EFFECTS,
        Ease::Curve(&CURVE_FAST_EFFECTS),
    );
    fade(animated, opacity)
}

fn draw_state_layer(
    painter: &mut Painter<'_>,
    state: &mut ControlCenter,
    hit: &ControlHit,
    base_w: f32,
    base_h: f32,
    rect: Rect,
    radius: f32,
    fg: Color,
    now: Instant,
    opacity: f32,
) {
    let key = hit_key(hit);
    let hovered = state.hover.as_ref() == Some(hit);
    let pressed = state.pressed.as_ref() == Some(hit);
    let fg_anim = state.color_anim(
        &format!("{key}:state-color"),
        fg,
        now,
        DURATION_SLOW_EFFECTS,
        Ease::Curve(&CURVE_SLOW_EFFECTS),
    );
    let state_target = if hovered || pressed { 0.08 } else { 0.0 };
    let state_opacity = state
        .scalar_anim(
            &format!("{key}:state-opacity"),
            state_target,
            now,
            DURATION_DEFAULT_EFFECTS,
            Ease::Curve(&CURVE_DEFAULT_EFFECTS),
        )
        .clamp(0.0, 1.0);
    let state_bg = fade(blend(fg_anim, state_opacity), opacity);
    if state_bg.a > 0 {
        painter.fill_rrect(rect.x, rect.y, rect.w, rect.h, radius, state_bg);
    }
    if let Some((press_x, press_y, circle_radius, alpha)) =
        state.ripple(&key, base_w, base_h, now, pressed)
    {
        let sx = if base_w > 0.0 { rect.w / base_w } else { 1.0 };
        let sy = if base_h > 0.0 { rect.h / base_h } else { 1.0 };
        let scale = ((sx * sy).max(0.0)).sqrt().max(0.0001);
        let end_radius = ripple_end_radius(press_x, press_y, base_w, base_h);
        painter.fill_ripple_circle_clipped(
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            radius,
            rect.x + press_x * sx,
            rect.y + press_y * sy,
            circle_radius * scale,
            end_radius * scale,
            fade(blend(fg_anim, alpha), opacity),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_round_control(
    painter: &mut Painter<'_>,
    state: &mut ControlCenter,
    hit: &ControlHit,
    rect: Rect,
    radius: f32,
    base_bg: Color,
    fg: Color,
    icon: &str,
    icon_size: f32,
    rotation: f32,
    revealed: bool,
    now: Instant,
    opacity: f32,
) {
    let key = hit_key(hit);
    let pressed = state.pressed.as_ref() == Some(hit);
    let reveal_opacity = state
        .scalar_anim(
            &format!("{key}:reveal-opacity"),
            if revealed { 1.0 } else { 0.0 },
            now,
            DURATION_FAST_EFFECTS,
            Ease::Curve(&CURVE_FAST_EFFECTS),
        )
        .clamp(0.0, 1.0);
    let scale_target =
        (if revealed { 1.0 } else { 0.6 }) * (if pressed { 0.93 } else { 1.0 });
    let button_scale = state
        .scalar_anim(
            &format!("{key}:scale"),
            scale_target,
            now,
            DURATION_FAST_SPATIAL,
            Ease::Curve(&CURVE_FAST_SPATIAL),
        )
        .max(0.0001);
    let visual = scaled_rect(rect, button_scale);
    let visual_radius = radius * button_scale;
    let total_opacity = opacity * reveal_opacity;
    let bg = state.color_anim(
        &key,
        base_bg,
        now,
        DURATION_FAST_EFFECTS,
        Ease::Curve(&CURVE_FAST_EFFECTS),
    );
    let bg = fade(bg, total_opacity);
    if bg.a > 0 {
        painter.fill_rrect(
            visual.x,
            visual.y,
            visual.w,
            visual.h,
            visual_radius,
            bg,
        );
    }
    draw_state_layer(
        painter,
        state,
        hit,
        rect.w,
        rect.h,
        visual,
        visual_radius,
        fg,
        now,
        total_opacity,
    );
    if total_opacity <= 0.001 {
        return;
    }
    let cx = visual.x + visual.w / 2.0;
    let cy = visual.y + visual.h / 2.0;
    let icon_color = fade(fg, total_opacity);
    let icon_px = icon_size * button_scale;
    if rotation.abs() < 0.01 {
        painter.draw_material_icon(icon, cx, cy, icon_px, icon_color);
    } else {
        painter.draw_material_icon_rotated(icon, cx, cy, icon_px, icon_color, rotation);
    }
}

fn draw_control_header(
    painter: &mut Painter<'_>,
    state: &mut ControlCenter,
    theme: &Theme,
    layout: &ControlLayout,
    now: Instant,
) {
    let origin_x = layout.margin;
    let origin_y = layout.content_y;
    let radius = control_radius(theme, 30.0, 30.0);
    let settings_rect = Rect::new(origin_x, origin_y, 30.0, 30.0);
    let edit_rect = Rect::new(origin_x + 34.0, origin_y, 30.0, 30.0);
    let power_rect = Rect::new(
        origin_x + (layout.content_width - 30.0).max(0.0),
        origin_y,
        30.0,
        30.0,
    );
    draw_round_control(
        painter,
        state,
        &ControlHit::Header(HeaderButton::Settings),
        settings_rect,
        radius,
        Color::TRANSPARENT,
        theme.on_surface,
        "settings",
        19.0,
        0.0,
        true,
        now,
        1.0,
    );
    let editing = state.editing;
    let edit_bg = if editing {
        theme.primary
    } else {
        Color::TRANSPARENT
    };
    let edit_fg = if editing {
        theme.on_primary
    } else {
        theme.on_surface
    };
    let edit_icon = if editing { "check" } else { "edit" };
    draw_round_control(
        painter,
        state,
        &ControlHit::Header(HeaderButton::Edit),
        edit_rect,
        radius,
        edit_bg,
        edit_fg,
        edit_icon,
        18.0,
        0.0,
        true,
        now,
        1.0,
    );
    draw_round_control(
        painter,
        state,
        &ControlHit::Header(HeaderButton::Power),
        power_rect,
        radius,
        Color::TRANSPARENT,
        theme.on_surface,
        "shutdown",
        19.0,
        0.0,
        true,
        now,
        1.0,
    );
}

fn draw_slider(
    painter: &mut Painter<'_>,
    state: &mut ControlCenter,
    theme: &Theme,
    scale: f32,
    id: ControlSlider,
    rect: Rect,
    target: f32,
    wavy: bool,
    now: Instant,
    opacity: f32,
) -> f32 {
    let (shown, visual) = state.slider_values(id, target, now, wavy);
    let (wave_amount, wave_phase) = if wavy {
        state.slider_wave(&slider_key(id), now)
    } else {
        (0.0, 0.0)
    };
    let key = slider_key(id);
    let primary = fade(
        state.color_anim(
            &format!("{key}:primary"),
            theme.primary,
            now,
            DURATION_SLOW_EFFECTS,
            Ease::Curve(&CURVE_SLOW_EFFECTS),
        ),
        opacity,
    );
    let remaining_color = state.color_anim(
        &format!("{key}:remaining"),
        theme.secondary_container,
        now,
        DURATION_SLOW_EFFECTS,
        Ease::Curve(&CURVE_SLOW_EFFECTS),
    );
    let s = scale.max(0.01);
    let height = rect.h.max(1.0);
    let track_h = even(height / 6.0, s);
    let handle_w = even(height / 9.0, s);
    let handle_h = even(height / 2.0, s);
    let gap = snap(height / 6.0, s);
    let left = snap(rect.x, s);
    let right = snap(rect.x + rect.w, s);
    let width = (right - left).max(0.0);
    let cy = snap(rect.y + height / 2.0, s);
    let clamped = if visual.is_finite() {
        visual.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let center_x = snap(left + clamped * width, s);
    let handle_x = snap(center_x - handle_w / 2.0, s);
    let fill = (handle_x - gap - left).max(0.0);
    let remaining_x = handle_x + handle_w + gap;
    let remaining_w = (right - remaining_x).max(0.0);
    let remaining_opacity = ((right - remaining_x).clamp(0.0, 16.0) / 16.0).clamp(0.0, 1.0);
    if remaining_w > 0.0 && remaining_opacity > 0.0 {
        let remaining = fade(remaining_color, remaining_opacity * opacity);
        painter.fill_rrect(
            remaining_x,
            cy - track_h / 2.0,
            remaining_w,
            track_h,
            control_radius(theme, remaining_w, track_h),
            remaining,
        );
    }
    if fill > 0.0 {
        if wave_amount >= 0.01 {
            let pad = track_h / 2.0;
            let end = fill - pad;
            let span = width.max(1.0);
            let amplitude = wave_amount * 2.2;
            let mut points: Vec<(f32, f32)> = Vec::new();
            if end <= pad {
                points.push((left + pad, cy));
            } else {
                let step = ((end - pad) / 40.0).clamp(2.0, 4.0);
                let mut px = pad;
                while px < end {
                    let angle = 5.0 * std::f32::consts::TAU * px / span
                        + wave_phase * std::f32::consts::TAU;
                    points.push((left + px, cy + amplitude * angle.sin()));
                    px += step;
                }
                let angle = 5.0 * std::f32::consts::TAU * end / span
                    + wave_phase * std::f32::consts::TAU;
                points.push((left + end, cy + amplitude * angle.sin()));
            }
            if points.len() >= 2 {
                painter.stroke_polyline_caps(&points, track_h, primary, theme.shape_full() > 0.0);
            } else if points.len() == 1 {
                painter.fill_rrect(
                    left,
                    cy - track_h / 2.0,
                    fill,
                    track_h,
                    control_radius(theme, fill, track_h),
                    primary,
                );
            }
        } else {
            painter.fill_rrect(
                left,
                cy - track_h / 2.0,
                fill,
                track_h,
                control_radius(theme, fill, track_h),
                primary,
            );
        }
    }
    painter.fill_rrect(
        handle_x,
        cy - handle_h / 2.0,
        handle_w,
        handle_h,
        control_radius(theme, handle_w, handle_h),
        primary,
    );
    shown
}

fn draw_percentage(
    painter: &mut Painter<'_>,
    right: f32,
    mid_y: f32,
    value: f32,
    color: Color,
) {
    let percent = (value.clamp(0.0, 1.0) * 100.0).round().max(0.0) as i32;
    let text = format!("{percent}%");
    let width = painter.text_width(&text, 14.0);
    painter.draw_text_left(&text, right - width, mid_y, 14.0, color);
}

fn draw_audio_rows(
    painter: &mut Painter<'_>,
    daemon: &DaemonState,
    state: &mut ControlCenter,
    theme: &Theme,
    layout: &ControlLayout,
    scale: f32,
    now: Instant,
) {
    let origin_x = layout.margin;
    let origin_y = layout.content_y;
    let row_radius = control_radius(theme, 36.0, 36.0);
    let expand_radius = control_radius(theme, 30.0, 30.0);
    let has_streams = !daemon.audio.streams.is_empty();

    let volume_y = origin_y + layout.volume_y;
    let volume_muted = daemon.audio.muted || daemon.audio.vol <= 0;
    let volume_bg = if volume_muted {
        theme.error_container
    } else {
        theme.secondary_container
    };
    let volume_fg = if volume_muted {
        theme.on_error_container
    } else {
        theme.on_secondary_container
    };
    let volume_icon = stream_icon(daemon.audio.vol as f64 / 100.0, daemon.audio.muted);
    let volume_button = Rect::new(origin_x, volume_y, 36.0, 36.0);
    draw_round_control(
        painter,
        state,
        &ControlHit::VolumeMute,
        volume_button,
        row_radius,
        volume_bg,
        volume_fg,
        volume_icon,
        20.0,
        0.0,
        true,
        now,
        1.0,
    );
    let volume_slider = layout
        .slider_rect(ControlSlider::Volume)
        .unwrap_or_else(|| Rect::new(origin_x + 46.0, volume_y, 0.0, 36.0));
    let volume_shown = draw_slider(
        painter,
        state,
        theme,
        scale,
        ControlSlider::Volume,
        volume_slider,
        slider_target(daemon, ControlSlider::Volume),
        true,
        now,
        1.0,
    );
    draw_percentage(
        painter,
        volume_slider.x + volume_slider.w + 50.0,
        volume_y + 18.0,
        volume_shown,
        if volume_muted {
            theme.on_surface_variant
        } else {
            theme.primary
        },
    );
    if has_streams {
        let expand_rect = Rect::new(
            origin_x + (layout.content_width - 30.0).max(0.0),
            volume_y + 3.0,
            30.0,
            30.0,
        );
        let target_rotation = if state.volume_expanded { 180.0 } else { 0.0 };
        let rotation = state.scalar_anim(
            "volume:expand:rotation",
            target_rotation,
            now,
            DURATION_FAST_EFFECTS,
            Ease::Curve(&CURVE_FAST_EFFECTS),
        );
        draw_round_control(
            painter,
            state,
            &ControlHit::VolumeExpand,
            expand_rect,
            expand_radius,
            Color::TRANSPARENT,
            theme.on_surface,
            "expand_more",
            20.0,
            rotation,
            true,
            now,
            1.0,
        );
    }

    let mic_y = origin_y + layout.mic_y;
    let mic_muted = daemon.audio.mic_muted;
    let mic_bg = if mic_muted {
        theme.error_container
    } else {
        theme.secondary_container
    };
    let mic_fg = if mic_muted {
        theme.on_error_container
    } else {
        theme.on_secondary_container
    };
    let mic_button = Rect::new(origin_x, mic_y, 36.0, 36.0);
    draw_round_control(
        painter,
        state,
        &ControlHit::MicMute,
        mic_button,
        row_radius,
        mic_bg,
        mic_fg,
        audio_mic_icon(daemon),
        20.0,
        0.0,
        true,
        now,
        1.0,
    );
    let mic_slider = layout
        .slider_rect(ControlSlider::Mic)
        .unwrap_or_else(|| Rect::new(origin_x + 46.0, mic_y, 0.0, 36.0));
    let mic_shown = draw_slider(
        painter,
        state,
        theme,
        scale,
        ControlSlider::Mic,
        mic_slider,
        slider_target(daemon, ControlSlider::Mic),
        true,
        now,
        1.0,
    );
    draw_percentage(
        painter,
        mic_slider.x + mic_slider.w + 50.0,
        mic_y + 18.0,
        mic_shown,
        if mic_muted {
            theme.on_surface_variant
        } else {
            theme.primary
        },
    );

    if let Some(brightness_y) = layout.brightness_y {
        let brightness_row_y = origin_y + brightness_y;
        let brightness_button = Rect::new(origin_x, brightness_row_y, 36.0, 36.0);
        painter.fill_rrect(
            brightness_button.x,
            brightness_button.y,
            brightness_button.w,
            brightness_button.h,
            row_radius,
            theme.secondary_container,
        );
        painter.draw_material_icon(
            brightness_icon(daemon.brightness),
            brightness_button.x + brightness_button.w / 2.0,
            brightness_button.y + brightness_button.h / 2.0,
            20.0,
            theme.on_secondary_container,
        );
        let brightness_slider = layout
            .slider_rect(ControlSlider::Brightness)
            .unwrap_or_else(|| Rect::new(origin_x + 46.0, brightness_row_y, 0.0, 36.0));
        let brightness_shown = draw_slider(
            painter,
            state,
            theme,
            scale,
            ControlSlider::Brightness,
            brightness_slider,
            slider_target(daemon, ControlSlider::Brightness),
            false,
            now,
            1.0,
        );
        draw_percentage(
            painter,
            brightness_slider.x + brightness_slider.w + 50.0,
            brightness_row_y + 18.0,
            brightness_shown,
            theme.primary,
        );
    }
}

fn snapshot_visual_rect(snapshot: &TileSnapshot, now: Instant) -> Rect {
    if let Some(anim) = &snapshot.move_anim {
        let elapsed = now.saturating_duration_since(anim.start).as_secs_f32();
        let progress = (elapsed / DURATION_FAST_SPATIAL.as_secs_f32()).clamp(0.0, 1.0);
        if progress < 1.0 {
            let eased = ease_value(Ease::Curve(&CURVE_FAST_SPATIAL), progress);
            return rect_lerp(anim.from, snapshot.rect, eased);
        }
    }
    snapshot.rect
}

fn set_content_clip(
    painter: &mut Painter<'_>,
    layout: &ControlLayout,
    card_w_px: f32,
    card_h_px: f32,
    card_r_px: f32,
    scale: f32,
    top: f32,
    bottom: f32,
) {
    let s = scale.max(0.01);
    let y0 = layout.margin.max(top);
    let y1 = (layout.margin + layout.viewport_height).min(bottom);
    let clip_y = (y0 * s).round();
    let clip_h = ((y1 - y0) * s).round().max(1.0);
    painter.set_clip_rounded(
        (layout.margin * s).round(),
        clip_y,
        (layout.content_width * s).round().max(1.0),
        clip_h,
        1.0,
        1.0,
        (card_w_px - 2.0).max(1.0),
        (card_h_px - 2.0).max(1.0),
        (card_r_px - 1.0).max(0.0),
    );
}

fn draw_app_volume(
    painter: &mut Painter<'_>,
    daemon: &DaemonState,
    state: &mut ControlCenter,
    theme: &Theme,
    layout: &ControlLayout,
    scale: f32,
    card_w_px: f32,
    card_h_px: f32,
    card_r_px: f32,
    now: Instant,
) {
    let Some(app_top) = layout.app_y else {
        return;
    };
    if layout.app_height <= 0.5 {
        return;
    }
    let opacity = state.panel_opacity("app", now);
    if opacity <= 0.001 {
        return;
    }
    let origin_x = layout.margin;
    let origin_y = layout.content_y;
    let y = origin_y + app_top;
    set_content_clip(
        painter,
        layout,
        card_w_px,
        card_h_px,
        card_r_px,
        scale,
        y,
        y + layout.app_height,
    );
    let streams = &daemon.audio.streams;
    let inner_h = LABEL_HEIGHTS
        + if streams.is_empty() {
            8.0 + LABEL_HEIGHTS
        } else {
            streams.len() as f32 * (8.0 + 42.0)
        };
    let full_h = inner_h + 20.0;
    let bg = fade(theme.surface_container_highest, opacity);
    painter.fill_rrect(
        origin_x,
        y,
        layout.content_width,
        full_h,
        theme.shape_extra_large(),
        bg,
    );
    let inner_x = origin_x + 10.0;
    let inner_width = (layout.content_width - 20.0).max(0.0);
    let muted = fade(theme.on_surface_variant, opacity);
    let accent = fade(theme.primary, opacity);
    let header_mid = y + 10.0 + LABEL_HEIGHTS / 2.0;
    let header_color = animated_label_color(
        state,
        "app:header:label",
        theme.on_surface_variant,
        now,
        opacity,
    );
    painter.draw_text_left("Application volume", inner_x, header_mid, 11.0, header_color);
    if streams.is_empty() {
        let empty_mid = y + 10.0 + LABEL_HEIGHTS + 8.0 + LABEL_HEIGHTS / 2.0;
        let empty_color = animated_label_color(
            state,
            "app:empty:label",
            theme.on_surface_variant,
            now,
            opacity,
        );
        painter.draw_text_centered(
            "No applications playing audio",
            inner_x + inner_width / 2.0,
            empty_mid,
            11.0,
            empty_color,
        );
    } else {
        let row_start = y + 10.0 + LABEL_HEIGHTS + 8.0;
        for (index, stream) in streams.iter().enumerate() {
            let row_y = row_start + index as f32 * (42.0 + 8.0);
            let muted_stream = stream.muted;
            let button_bg = if muted_stream {
                theme.error_container
            } else {
                theme.secondary_container
            };
            let button_fg = if muted_stream {
                theme.on_error_container
            } else {
                theme.on_secondary_container
            };
            let button_rect = Rect::new(inner_x, row_y + 4.0, 34.0, 34.0);
            draw_round_control(
                painter,
                state,
                &ControlHit::StreamMute(stream.id),
                button_rect,
                control_radius(theme, 34.0, 34.0),
                button_bg,
                button_fg,
                stream_icon(stream.level, stream.muted),
                18.0,
                0.0,
                true,
                now,
                opacity,
            );
            let middle_x = inner_x + 44.0;
            let middle_width = (inner_width - 94.0).max(0.0);
            let name = if stream.name.is_empty() {
                "Application"
            } else {
                stream.name.as_str()
            };
            if middle_width > 0.0 {
                let name_color = animated_label_color(
                    state,
                    &format!("stream:{}:label", stream.id),
                    if muted_stream {
                        theme.on_surface_variant
                    } else {
                        theme.on_surface
                    },
                    now,
                    opacity,
                );
                painter.draw_text_elided(
                    name,
                    middle_x,
                    row_y + 7.0,
                    11.0,
                    name_color,
                    middle_width,
                );
            }
            let slider_rect = layout
                .slider_rect(ControlSlider::Stream(stream.id))
                .unwrap_or_else(|| Rect::new(middle_x, row_y + 14.0, middle_width, 28.0));
            let shown = draw_slider(
                painter,
                state,
                theme,
                scale,
                ControlSlider::Stream(stream.id),
                slider_rect,
                slider_target(daemon, ControlSlider::Stream(stream.id)),
                false,
                now,
                opacity,
            );
            draw_percentage(
                painter,
                inner_x + inner_width,
                row_y + 21.0,
                shown,
                if muted_stream { muted } else { accent },
            );
        }
    }
    set_content_clip(
        painter,
        layout,
        card_w_px,
        card_h_px,
        card_r_px,
        scale,
        f32::NEG_INFINITY,
        f32::INFINITY,
    );
}

fn draw_tile_icon(
    painter: &mut Painter<'_>,
    icon: &str,
    cx: f32,
    cy: f32,
    size: f32,
    active: Color,
    inactive: Color,
    checked_anim: f32,
    opacity: f32,
) {
    let checked = checked_anim.clamp(0.0, 1.0);
    if size <= 0.0 || opacity <= 0.0 {
        return;
    }
    if checked < 0.999 {
        let color = fade(inactive, opacity * (1.0 - checked));
        if color.a > 0 {
            painter.draw_material_icon(icon, cx, cy, size, color);
        }
    }
    if checked > 0.001 {
        let color = fade(active, opacity * checked);
        if color.a > 0 {
            painter.draw_material_icon(icon, cx, cy, size, color);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_tile_snapshot(
    painter: &mut Painter<'_>,
    state: &mut ControlCenter,
    theme: &Theme,
    snapshot: &TileSnapshot,
    rect: Rect,
    zoom: f32,
    anim_opacity: f32,
    editing: bool,
    dragging: bool,
    now: Instant,
) {
    let id = snapshot.tile.id;
    let wide = clamped_span(snapshot.tile.span) == 2;
    let pressed_circle = wide && state.pressed.as_ref() == Some(&ControlHit::TileCircle(id));
    let pressed_body = state.pressed.as_ref() == Some(&ControlHit::TileBody(id));
    let scale_target = if dragging {
        1.04
    } else if pressed_body || pressed_circle {
        0.97
    } else {
        1.0
    };
    let state_scale = state.scalar_anim(
        &format!("tile:{}:scale", id.as_str()),
        scale_target,
        now,
        DURATION_FAST_SPATIAL,
        Ease::Curve(&CURVE_FAST_SPATIAL),
    );
    let opacity = anim_opacity
        * if dragging {
            0.92
        } else if snapshot.interactive {
            1.0
        } else {
            0.5
        };
    if opacity <= 0.001 {
        return;
    }
    let total_zoom = zoom * state_scale;
    let visual = scaled_rect(rect, total_zoom);
    let radius = control_radius(theme, rect.w, rect.h) * total_zoom;
    let bg_target = if snapshot.checked {
        theme.primary
    } else {
        theme.surface_container_highest
    };
    let bg = state.color_anim(
        &format!("tile:{}:bg", id.as_str()),
        bg_target,
        now,
        DURATION_DEFAULT_EFFECTS,
        Ease::Curve(&CURVE_DEFAULT_EFFECTS),
    );
    let bg = fade(bg, opacity);
    if bg.a > 0 {
        painter.fill_rrect(visual.x, visual.y, visual.w, visual.h, radius, bg);
    }
    if !editing && snapshot.interactive {
        let body_fg = if snapshot.checked {
            theme.on_primary
        } else {
            theme.on_surface
        };
        draw_state_layer(
            painter,
            state,
            &ControlHit::TileBody(id),
            rect.w,
            rect.h,
            visual,
            radius,
            body_fg,
            now,
            opacity,
        );
    }
    let checked = state.scalar_anim(
        &format!("tile:{}:checked", id.as_str()),
        if snapshot.checked { 1.0 } else { 0.0 },
        now,
        DURATION_FAST_EFFECTS,
        Ease::OutCubic,
    )
    .clamp(0.0, 1.0);
    let cx = rect.x + rect.w / 2.0;
    let cy = rect.y + rect.h / 2.0;
    let map_x = |x: f32| cx + (x - cx) * total_zoom;
    let map_y = |y: f32| cy + (y - cy) * total_zoom;
    let map_rect = |r: Rect| Rect {
        x: map_x(r.x),
        y: map_y(r.y),
        w: r.w * total_zoom,
        h: r.h * total_zoom,
    };
    if wide {
        let circle_size = (rect.h - 20.0).clamp(0.0, 44.0);
        if circle_size > 0.0 {
            let circle_base = Rect::new(
                rect.x + 8.0,
                rect.y + (rect.h - circle_size) / 2.0,
                circle_size,
                circle_size,
            );
            let circle_visual = map_rect(circle_base);
            let circle_radius =
                control_radius(theme, circle_base.w, circle_base.h) * total_zoom;
            let circle_target = if snapshot.checked {
                theme.on_primary
            } else {
                fade(theme.on_surface, 0.12)
            };
            let circle_bg = state.color_anim(
                &format!("tile:{}:circle", id.as_str()),
                circle_target,
                now,
                DURATION_DEFAULT_EFFECTS,
                Ease::Curve(&CURVE_DEFAULT_EFFECTS),
            );
            let circle_bg = fade(circle_bg, opacity);
            if circle_bg.a > 0 {
                painter.fill_rrect(
                    circle_visual.x,
                    circle_visual.y,
                    circle_visual.w,
                    circle_visual.h,
                    circle_radius,
                    circle_bg,
                );
            }
            if !editing && snapshot.interactive {
                let circle_fg = if snapshot.checked {
                    theme.primary
                } else {
                    theme.on_surface
                };
                draw_state_layer(
                    painter,
                    state,
                    &ControlHit::TileCircle(id),
                    circle_base.w,
                    circle_base.h,
                    circle_visual,
                    circle_radius,
                    circle_fg,
                    now,
                    opacity,
                );
            }
            draw_tile_icon(
                painter,
                snapshot.icon,
                circle_visual.x + circle_visual.w / 2.0,
                circle_visual.y + circle_visual.h / 2.0,
                20.0 * total_zoom,
                theme.primary,
                theme.on_surface,
                checked,
                opacity,
            );
            let label_x = rect.x + 8.0 + circle_size + 10.0;
            let label_width = (rect.x + rect.w - 8.0 - label_x).max(0.0);
            if label_width > 0.0 {
                let label_fg_target = if snapshot.checked {
                    theme.on_primary
                } else {
                    theme.on_surface
                };
                let label_fg = state.color_anim(
                    &format!("tile:{}:label", id.as_str()),
                    label_fg_target,
                    now,
                    DURATION_FAST_EFFECTS,
                    Ease::Curve(&CURVE_FAST_EFFECTS),
                );
                let label_fg = fade(label_fg, opacity);
                let mapped_x = map_x(label_x);
                let mapped_width = label_width * total_zoom;
                let font_size = 11.0 * total_zoom;
                if label_fg.a > 0 && mapped_width > 0.0 && font_size > 0.0 {
                    painter.draw_text_elided(
                        &snapshot.label,
                        mapped_x,
                        cy,
                        font_size,
                        label_fg,
                        mapped_width,
                    );
                }
            }
        }
    } else {
        draw_tile_icon(
            painter,
            snapshot.icon,
            cx,
            cy,
            22.0 * total_zoom,
            theme.on_primary,
            theme.on_surface,
            checked,
            opacity,
        );
    }
    let revealed = editing && !dragging;
    let edit_radius = control_radius(theme, 22.0, 22.0) * total_zoom;
    let remove_rect = map_rect(Rect::new(rect.x, rect.y, 22.0, 22.0));
    draw_round_control(
        painter,
        state,
        &ControlHit::TileRemove(id),
        remove_rect,
        edit_radius,
        theme.secondary_container,
        theme.on_secondary_container,
        "remove",
        13.0 * total_zoom,
        0.0,
        revealed,
        now,
        opacity,
    );
    let resize_rect = map_rect(Rect::new(
        rect.x + rect.w - 22.0,
        rect.y + rect.h - 22.0,
        22.0,
        22.0,
    ));
    draw_round_control(
        painter,
        state,
        &ControlHit::TileResize(id),
        resize_rect,
        edit_radius,
        theme.secondary_container,
        theme.on_secondary_container,
        if wide {
            "collapse_content"
        } else {
            "expand_content"
        },
        13.0 * total_zoom,
        0.0,
        revealed,
        now,
        opacity,
    );
}

fn draw_current_tile(
    painter: &mut Painter<'_>,
    state: &mut ControlCenter,
    theme: &Theme,
    snapshot: &TileSnapshot,
    layout: &ControlLayout,
    now: Instant,
) {
    let id = snapshot.tile.id;
    let dragging = state.drag_tile == Some(id);
    let editing = state.editing;
    let drag_offset = if dragging {
        state.drag_offset()
    } else {
        (0.0, 0.0)
    };
    let enter = state.tile_enter.get(&id).copied();
    let (zoom, opacity) = if let Some(start) = enter {
        let elapsed = now.saturating_duration_since(start).as_secs_f32();
        let op_progress =
            (elapsed / DURATION_FAST_EFFECTS.as_secs_f32()).clamp(0.0, 1.0);
        let opacity = ease_value(Ease::Curve(&CURVE_FAST_EFFECTS), op_progress);
        let scale_progress =
            (elapsed / DURATION_FAST_SPATIAL.as_secs_f32()).clamp(0.0, 1.0);
        let scale = ease_value(Ease::Curve(&CURVE_FAST_SPATIAL), scale_progress);
        (0.85 + 0.15 * scale, opacity)
    } else {
        (1.0, 1.0)
    };
    let mut rect = snapshot_visual_rect(snapshot, now);
    rect.y -= layout.scroll;
    rect.x += drag_offset.0;
    rect.y += drag_offset.1;
    draw_tile_snapshot(
        painter,
        state,
        theme,
        snapshot,
        rect,
        zoom,
        opacity,
        editing,
        dragging,
        now,
    );
}

fn draw_tile_grid(
    painter: &mut Painter<'_>,
    state: &mut ControlCenter,
    theme: &Theme,
    layout: &ControlLayout,
    scale: f32,
    now: Instant,
) {
    if layout.grid_top.is_some() {
        for slot in &layout.empty_slots {
            let opacity = state.scalar_anim(
                &format!("slot:{slot}:opacity"),
                if state.editing { 1.0 } else { 0.0 },
                now,
                DURATION_FAST_EFFECTS,
                Ease::Curve(&CURVE_FAST_EFFECTS),
            );
            if opacity <= 0.001 {
                continue;
            }
            if let Some(rect) = layout.slot_rect(*slot as i64, 1) {
                let zoom = state.scalar_anim(
                    &format!("slot:{slot}:scale"),
                    if state.editing { 1.0 } else { 0.85 },
                    now,
                    DURATION_FAST_SPATIAL,
                    Ease::Curve(&CURVE_FAST_SPATIAL),
                );
                let visual = scaled_rect(rect, zoom);
                let radius = control_radius(theme, rect.w, rect.h) * zoom;
                let color = fade(theme.outline_variant_role, 0.55 * opacity);
                painter.stroke_rrect(
                    visual.x,
                    visual.y,
                    visual.w,
                    visual.h,
                    radius,
                    1.0 / scale.max(0.01),
                    color,
                );
            }
        }
    }
    let exiting = state.exiting_tiles.clone();
    for exit in exiting {
        let elapsed = now.saturating_duration_since(exit.start);
        let scale_progress =
            (elapsed.as_secs_f32() / DURATION_FAST_SPATIAL.as_secs_f32()).clamp(0.0, 1.0);
        let scale = ease_value(Ease::Curve(&CURVE_FAST_SPATIAL), scale_progress);
        let op_progress =
            (elapsed.as_secs_f32() / DURATION_FAST_EFFECTS.as_secs_f32()).clamp(0.0, 1.0);
        let op = ease_value(Ease::Curve(&CURVE_FAST_EFFECTS), op_progress);
        let zoom = 1.0 - 0.15 * scale;
        let opacity = 1.0 - op;
        let mut rect = snapshot_visual_rect(&exit.snapshot, now);
        rect.y -= layout.scroll;
        draw_tile_snapshot(
            painter,
            state,
            theme,
            &exit.snapshot,
            rect,
            zoom,
            opacity,
            state.editing,
            false,
            now,
        );
    }
    let snapshots: Vec<TileSnapshot> = state
        .tiles
        .iter()
        .filter_map(|tile| state.tile_snapshots.get(&tile.id).cloned())
        .collect();
    for snapshot in &snapshots {
        if state.drag_tile == Some(snapshot.tile.id) {
            continue;
        }
        draw_current_tile(painter, state, theme, snapshot, layout, now);
    }
    if let Some(rect) = layout.drag_target_rect {
        let radius = control_radius(theme, rect.w, rect.h);
        painter.stroke_rrect(
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            radius,
            1.0 / scale.max(0.01),
            theme.primary,
        );
    }
    for snapshot in &snapshots {
        if state.drag_tile != Some(snapshot.tile.id) {
            continue;
        }
        draw_current_tile(painter, state, theme, snapshot, layout, now);
    }
}

fn draw_unused_tiles(
    painter: &mut Painter<'_>,
    daemon: &DaemonState,
    state: &mut ControlCenter,
    theme: &Theme,
    layout: &ControlLayout,
    scale: f32,
    card_w_px: f32,
    card_h_px: f32,
    card_r_px: f32,
    now: Instant,
) {
    let Some(unused_top) = layout.unused_y else {
        return;
    };
    if layout.unused_height <= 0.5 {
        return;
    }
    let opacity = state.panel_opacity("unused", now);
    if opacity <= 0.001 {
        return;
    }
    let origin_x = layout.margin;
    let y = layout.content_y + unused_top;
    set_content_clip(
        painter,
        layout,
        card_w_px,
        card_h_px,
        card_r_px,
        scale,
        y,
        y + layout.unused_height,
    );
    let unused = state.unused_tiles();
    let slot_size = layout.tile_slot_size;
    let item_h = slot_size + 18.0;
    for (index, id) in unused.iter().enumerate() {
        let col = (index % TILE_COLUMNS) as f32;
        let row = (index / TILE_COLUMNS) as f32;
        let x = origin_x + col * layout.tile_step;
        let button_y = y + row * (item_h + TILE_GAP);
        let base_rect = Rect::new(x, button_y, slot_size, slot_size);
        let pressed = state.pressed.as_ref() == Some(&ControlHit::UnusedTile(*id));
        let zoom = state.scalar_anim(
            &format!("unused:{}:scale", id.as_str()),
            if pressed { 0.95 } else { 1.0 },
            now,
            DURATION_FAST_SPATIAL,
            Ease::Curve(&CURVE_FAST_SPATIAL),
        );
        let visual = scaled_rect(base_rect, zoom);
        let radius = control_radius(theme, slot_size, slot_size) * zoom;
        let bg = fade(theme.surface_container_highest, opacity);
        if bg.a > 0 {
            painter.fill_rrect(visual.x, visual.y, visual.w, visual.h, radius, bg);
        }
        draw_state_layer(
            painter,
            state,
            &ControlHit::UnusedTile(*id),
            base_rect.w,
            base_rect.h,
            visual,
            radius,
            theme.on_surface,
            now,
            opacity,
        );
        let icon_color = fade(theme.on_surface, opacity);
        if icon_color.a > 0 {
            painter.draw_material_icon(
                tile_icon(*id, daemon),
                visual.x + visual.w / 2.0,
                visual.y + visual.h / 2.0,
                22.0 * zoom,
                icon_color,
            );
        }
        let label = tile_label(*id, daemon);
        let text = if painter.text_width(label, 10.0) > slot_size {
            painter.truncate_elided(label, 10.0, slot_size)
        } else {
            label.to_string()
        };
        let label_color = animated_label_color(
            state,
            &format!("unused:{}:label", id.as_str()),
            theme.on_surface_variant,
            now,
            opacity,
        );
        painter.draw_text_centered(
            &text,
            x + slot_size / 2.0,
            button_y + slot_size + 4.0 + 6.0,
            10.0,
            label_color,
        );
    }
    set_content_clip(
        painter,
        layout,
        card_w_px,
        card_h_px,
        card_r_px,
        scale,
        f32::NEG_INFINITY,
        f32::INFINITY,
    );
}

fn eth_toggle_stroke(pressed: bool, checked: bool) -> [(f32, f32); 4] {
    if pressed {
        if checked {
            [(0.2, 0.5), (0.4, 0.5), (0.4, 0.5), (0.8, 0.5)]
        } else {
            [(0.2, 0.5), (0.8, 0.5), (0.2, 0.5), (0.8, 0.5)]
        }
    } else if checked {
        [(0.15, 0.5), (0.4, 0.7), (0.4, 0.7), (0.85, 0.2)]
    } else {
        [(0.15, 0.15), (0.85, 0.85), (0.15, 0.85), (0.85, 0.15)]
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_eth_toggle(
    painter: &mut Painter<'_>,
    state: &mut ControlCenter,
    theme: &Theme,
    hit: &ControlHit,
    rect: Rect,
    checked: bool,
    usable: bool,
    scale: f32,
    now: Instant,
    opacity: f32,
) {
    let key = hit_key(hit);
    let bg_target = if !usable {
        if checked {
            blend(theme.on_surface, 0.12)
        } else {
            blend(theme.surface_container_highest, 0.38)
        }
    } else if checked {
        theme.primary
    } else {
        theme.surface_container_highest
    };
    let bg = state.color_anim(
        &format!("{key}:track"),
        bg_target,
        now,
        DURATION_SLOW_EFFECTS,
        Ease::Curve(&CURVE_SLOW_EFFECTS),
    );
    let radius = control_radius(theme, rect.w, rect.h);
    painter.fill_rrect(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        radius,
        fade(bg, opacity),
    );
    let handle_size = even((rect.h - 4.0).max(0.0), scale).min(rect.w).max(0.0);
    if handle_size <= 0.0 {
        return;
    }
    let target_x = if checked {
        rect.w - handle_size - 2.0
    } else {
        2.0
    };
    let handle_offset = state.scalar_anim(
        &format!("{key}:handle"),
        target_x,
        now,
        DURATION_FAST_SPATIAL,
        Ease::Curve(&CURVE_FAST_SPATIAL),
    );
    let handle_x = rect.x + handle_offset;
    let handle_y = rect.y + (rect.h - handle_size) / 2.0;
    let handle_radius = control_radius(theme, handle_size, handle_size);
    let handle_target = if !usable {
        if checked {
            theme.surface
        } else {
            blend(theme.on_surface, 0.12)
        }
    } else if checked {
        theme.on_primary
    } else {
        theme.outline_role
    };
    let handle_color = state.color_anim(
        &format!("{key}:handle-color"),
        handle_target,
        now,
        DURATION_SLOW_EFFECTS,
        Ease::Curve(&CURVE_SLOW_EFFECTS),
    );
    painter.fill_rrect(
        handle_x,
        handle_y,
        handle_size,
        handle_size,
        handle_radius,
        fade(handle_color, opacity),
    );
    let pressed = usable && state.pressed.as_ref() == Some(hit);
    let hovered = usable && state.hover.as_ref() == Some(hit);
    let overlay_target = if pressed {
        0.1
    } else if hovered {
        0.08
    } else {
        0.0
    };
    let overlay_opacity = state.scalar_anim(
        &format!("{key}:overlay"),
        overlay_target,
        now,
        DURATION_DEFAULT_EFFECTS,
        Ease::Curve(&CURVE_DEFAULT_EFFECTS),
    );
    if overlay_opacity > 0.001 {
        let overlay_target = if checked {
            theme.primary
        } else {
            theme.on_surface
        };
        let overlay_color = state.color_anim(
            &format!("{key}:overlay-color"),
            overlay_target,
            now,
            DURATION_SLOW_EFFECTS,
            Ease::Curve(&CURVE_SLOW_EFFECTS),
        );
        painter.fill_rrect(
            handle_x,
            handle_y,
            handle_size,
            handle_size,
            handle_radius,
            fade(blend(overlay_color, overlay_opacity), opacity),
        );
    }
    let icon_size = even((handle_size - 12.0).max(0.0), scale).max(0.0);
    if icon_size <= 0.0 {
        return;
    }
    let stroke_target = if !usable {
        if checked {
            theme.outline_role
        } else {
            theme.surface_container
        }
    } else if checked {
        theme.primary
    } else {
        theme.surface_container_highest
    };
    let stroke_color = state.color_anim(
        &format!("{key}:icon"),
        stroke_target,
        now,
        DURATION_SLOW_EFFECTS,
        Ease::Curve(&CURVE_SLOW_EFFECTS),
    );
    let stroke = fade(stroke_color, opacity);
    if stroke.a == 0 {
        return;
    }
    let w = icon_size;
    let h = icon_size;
    let [start1, end1, start2, end2] = eth_toggle_stroke(pressed, checked);
    let mut point = |name: &str, (fx, fy): (f32, f32)| -> (f32, f32) {
        let x = state.scalar_anim(
            &format!("{key}:stroke:{name}:x"),
            fx * w,
            now,
            DURATION_FAST_SPATIAL,
            Ease::Curve(&CURVE_FAST_SPATIAL),
        );
        let y = state.scalar_anim(
            &format!("{key}:stroke:{name}:y"),
            fy * h,
            now,
            DURATION_FAST_SPATIAL,
            Ease::Curve(&CURVE_FAST_SPATIAL),
        );
        (x, y)
    };
    let start1 = point("start1", start1);
    let end1 = point("end1", end1);
    let start2 = point("start2", start2);
    let end2 = point("end2", end2);
    let icon_x = handle_x + handle_size / 2.0 - icon_size / 2.0;
    let icon_y = handle_y + handle_size / 2.0 - icon_size / 2.0;
    let round_cap = theme.shape_full() > 0.0;
    painter.stroke_polyline_caps(
        &[
            (icon_x + start1.0, icon_y + start1.1),
            (icon_x + end1.0, icon_y + end1.1),
        ],
        2.4,
        stroke,
        round_cap,
    );
    painter.stroke_polyline_caps(
        &[
            (icon_x + start2.0, icon_y + start2.1),
            (icon_x + end2.0, icon_y + end2.1),
        ],
        2.4,
        stroke,
        round_cap,
    );
}

fn network_row_action_rects(
    daemon: &DaemonState,
    network: &WifiNetwork,
    row: Rect,
) -> (Option<Rect>, Option<Rect>) {
    let mut cursor = row.x + row.w - 6.0;
    let forget = if daemon
        .net_known_ssids
        .iter()
        .any(|item| item == &network.ssid)
    {
        let rect = Rect::new(cursor - 22.0, row.y + 3.0, 22.0, 22.0);
        cursor = rect.x - 8.0;
        Some(rect)
    } else {
        None
    };
    let disconnect = if network_row_is_active(daemon, network) {
        let rect = Rect::new(cursor - 22.0, row.y + 3.0, 22.0, 22.0);
        Some(rect)
    } else {
        None
    };
    (forget, disconnect)
}

#[allow(clippy::too_many_arguments)]
fn draw_network_row(
    painter: &mut Painter<'_>,
    daemon: &DaemonState,
    state: &mut ControlCenter,
    theme: &Theme,
    network: &WifiNetwork,
    row: Rect,
    now: Instant,
    opacity: f32,
) {
    let ssid = network.ssid.as_str();
    let active = network_row_is_active(daemon, network);
    let connecting = daemon.net_connecting == ssid;
    let needs_password = network_row_needs_password(daemon, network);
    let muted = fade(theme.on_surface_variant, opacity);
    let accent = fade(theme.primary, opacity);
    let radius = control_radius(theme, row.w, row.h);
    let hit = ControlHit::NetworkRow(ssid.to_string());
    let key = hit_key(&hit);
    let highlighted = state.hover.as_ref() == Some(&hit) || state.pressed.as_ref() == Some(&hit);
    if highlighted {
        painter.fill_rrect(
            row.x,
            row.y,
            row.w,
            row.h,
            radius,
            fade(theme.secondary_container, opacity),
        );
    }
    let mid_y = row.y + row.h / 2.0;
    let signal = if connecting {
        wifi_icon((state.connecting_step * 25) as i32)
    } else {
        wifi_icon(network.sig)
    };
    painter.draw_material_icon(
        signal,
        row.x + 16.0,
        mid_y,
        14.0,
        if active || connecting { accent } else { muted },
    );
    let (forget_rect, disconnect_rect) = network_row_action_rects(daemon, network, row);
    if let Some(rect) = forget_rect {
        draw_round_control(
            painter,
            state,
            &ControlHit::NetworkForget(ssid.to_string()),
            rect,
            control_radius(theme, 22.0, 22.0),
            Color::TRANSPARENT,
            muted,
            "trash",
            13.0,
            0.0,
            true,
            now,
            opacity,
        );
    }
    if let Some(rect) = disconnect_rect {
        draw_round_control(
            painter,
            state,
            &ControlHit::NetworkDisconnect(ssid.to_string()),
            rect,
            control_radius(theme, 22.0, 22.0),
            Color::TRANSPARENT,
            accent,
            "link-off",
            13.0,
            0.0,
            true,
            now,
            opacity,
        );
    }
    let right_edge = row.x + row.w - 6.0;
    let mut cursor = disconnect_rect
        .or(forget_rect)
        .map(|rect| rect.x - 8.0)
        .unwrap_or(right_edge);
    if active || needs_password {
        let status_x = cursor - 14.0;
        let status_icon = if active { "check" } else { "wifi-lock" };
        painter.draw_material_icon(
            status_icon,
            status_x + 7.0,
            mid_y,
            13.0,
            if active { accent } else { muted },
        );
        cursor = status_x - 8.0;
    }
    let label_x = row.x + 32.0;
    let label_width = (cursor - label_x).max(0.0);
    if label_width > 0.0 {
        let label_color = state.color_anim(
            &format!("{key}:label"),
            if active || connecting {
                theme.on_surface
            } else {
                theme.on_surface_variant
            },
            now,
            DURATION_FAST_EFFECTS,
            Ease::Curve(&CURVE_FAST_EFFECTS),
        );
        painter.draw_text_elided(
            ssid,
            label_x,
            mid_y,
            12.0,
            fade(label_color, opacity),
            label_width,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_network(
    painter: &mut Painter<'_>,
    daemon: &DaemonState,
    state: &mut ControlCenter,
    theme: &Theme,
    layout: &ControlLayout,
    scale: f32,
    card_w_px: f32,
    card_h_px: f32,
    card_r_px: f32,
    now: Instant,
) {
    let _ = (card_w_px, card_h_px, card_r_px);
    let Some(plan) = layout.net_plan.as_ref() else {
        return;
    };
    if layout.net_height <= 0.5 {
        return;
    }
    let Some(target) = layout.net_rect else {
        return;
    };
    let opacity = state.panel_opacity("net", now);
    if opacity <= 0.001 {
        return;
    }
    let progress = opacity.clamp(0.0, 1.0);
    let origin = layout.net_origin.unwrap_or(target);
    let rect = rect_lerp(origin, target, progress);
    if rect.w <= 0.5 || rect.h <= 0.5 {
        return;
    }
    let origin_radius =
        control_radius(theme, origin.w, origin.h).min(origin.w.min(origin.h) / 2.0);
    let target_radius = theme.shape_extra_large().min(target.w.min(target.h) / 2.0);
    let radius = origin_radius + (target_radius - origin_radius) * progress;
    let scrim_alpha = (opacity * progress * 0.45).clamp(0.0, 1.0);
    if scrim_alpha > 0.001 {
        painter.fill_rrect(
            layout.margin,
            layout.margin,
            layout.content_width,
            layout.viewport_height,
            theme.shape_extra_large(),
            Color::rgba(0, 0, 0, (scrim_alpha * 255.0).round() as u8),
        );
    }
    painter.fill_rrect(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        radius,
        fade(theme.surface_container_highest, opacity),
    );
    let s = scale.max(0.01);
    let offset_x = (rect.x - target.x) * s;
    let offset_y = (rect.y - target.y) * s;
    painter.set_offset_px(offset_x, offset_y);
    let clip_x = target.x * s;
    let clip_y = target.y * s;
    let clip_w = (rect.w * s).max(1.0);
    let clip_h = (rect.h * s).max(1.0);
    let clip_r = (radius * s).max(0.0);
    painter.set_clip_rounded(
        clip_x,
        clip_y,
        clip_w,
        clip_h,
        clip_x,
        clip_y,
        clip_w,
        clip_h,
        clip_r,
    );
    let origin_x = target.x;
    let origin_y = target.y;
    let inner_x = origin_x + 10.0;
    let inner_width = (layout.content_width - 20.0).max(0.0);
    let inner_right = inner_x + inner_width;
    let on = fade(theme.on_surface, opacity);
    let muted = fade(theme.on_surface_variant, opacity);
    let accent = fade(theme.primary, opacity);
    let track = fade(theme.secondary_container, opacity);
    let header_y = origin_y + plan.header_y;
    let header_mid = header_y + 13.0;
    let title_color =
        animated_label_color(state, "net:header:title", theme.on_surface, now, opacity);
    let title_width = painter.draw_text_left("Wi-Fi", inner_x, header_mid, 12.0, title_color);
    let close_rect = Rect::new(inner_x + inner_width - 26.0, header_y, 26.0, 26.0);
    draw_round_control(
        painter,
        state,
        &ControlHit::NetworkClose,
        close_rect,
        control_radius(theme, 26.0, 26.0),
        Color::TRANSPARENT,
        theme.on_surface,
        "close",
        16.0,
        0.0,
        true,
        now,
        opacity,
    );
    let mut controls_left = close_rect.x;
    if daemon.net_wifi_present {
        let refresh_rect = Rect::new(close_rect.x - 6.0 - 26.0, header_y, 26.0, 26.0);
        draw_round_control(
            painter,
            state,
            &ControlHit::NetworkRefresh,
            refresh_rect,
            control_radius(theme, 26.0, 26.0),
            Color::TRANSPARENT,
            theme.on_surface,
            "refresh",
            16.0,
            0.0,
            true,
            now,
            opacity,
        );
        controls_left = refresh_rect.x;
    }
    let mut status_right = controls_left - 6.0;
    if !daemon.net_last_error.is_empty() {
        let error_width = painter
            .text_width(&daemon.net_last_error, 10.0)
            .min(100.0)
            .max(0.0);
        let error_x = (status_right - error_width).max(inner_x);
        let available = (status_right - error_x).max(0.0);
        if available > 0.0 {
            let error_color =
                animated_label_color(state, "net:header:error", theme.error, now, opacity);
            painter.draw_text_elided(
                &daemon.net_last_error,
                error_x,
                header_mid,
                10.0,
                error_color,
                available,
            );
        }
        status_right = error_x - 6.0;
    }
    let status_text = if !daemon.net_connecting.is_empty() {
        format!("connecting to {}", daemon.net_connecting)
    } else if daemon.net_scanning {
        "scanning".to_string()
    } else {
        String::new()
    };
    if !status_text.is_empty() {
        let status_x = inner_x + title_width + 6.0;
        let status_width = (status_right - status_x).min(130.0).max(0.0);
        if status_width > 0.0 {
            let status_color = animated_label_color(
                state,
                "net:header:status",
                theme.on_surface_variant,
                now,
                opacity,
            );
            painter.draw_text_elided(
                &status_text,
                status_x,
                header_mid,
                11.0,
                status_color,
                status_width,
            );
        }
    }
    if let Some(prompt_top) = plan.prompt_y {
        let label_top = origin_y + prompt_top;
        let label = format!("Password for {}", state.password_for);
        let prompt_color = animated_label_color(
            state,
            "net:pw:label",
            theme.on_surface,
            now,
            opacity,
        );
        painter.draw_text_elided(
            &label,
            inner_x,
            label_top + LABEL_HEIGHTS / 2.0,
            11.0,
            prompt_color,
            inner_width,
        );
        let input_y = label_top + LABEL_HEIGHTS + 6.0;
        let input_rect = Rect::new(inner_x, input_y, inner_width, 30.0);
        let input_radius = control_radius(theme, input_rect.w, input_rect.h);
        painter.fill_rrect(
            input_rect.x,
            input_rect.y,
            input_rect.w,
            input_rect.h,
            input_radius,
            track,
        );
        painter.stroke_rrect(
            input_rect.x,
            input_rect.y,
            input_rect.w,
            input_rect.h,
            input_radius,
            1.5,
            accent,
        );
        let masked = "•".repeat(state.password_input.chars().count());
        let input_text_width = (input_rect.w - 24.0).max(0.0);
        if !masked.is_empty() && input_text_width > 0.0 {
            painter.draw_text_elided(
                &masked,
                input_rect.x + 12.0,
                input_rect.y + input_rect.h / 2.0,
                12.0,
                on,
                input_text_width,
            );
        }
        let buttons_y = input_rect.y + input_rect.h + 6.0;
        let cancel_rect = Rect::new(inner_x + inner_width - 148.0, buttons_y, 64.0, 28.0);
        let button_radius = control_radius(theme, cancel_rect.w, cancel_rect.h);
        if state.pressed.as_ref() == Some(&ControlHit::PasswordCancel) {
            painter.fill_rrect(
                cancel_rect.x,
                cancel_rect.y,
                cancel_rect.w,
                cancel_rect.h,
                button_radius,
                track,
            );
        }
        let cancel_label = animated_label_color(
            state,
            "net:pw:cancel:label",
            theme.primary,
            now,
            opacity,
        );
        painter.draw_text_centered(
            "Cancel",
            cancel_rect.x + cancel_rect.w / 2.0,
            cancel_rect.y + cancel_rect.h / 2.0,
            12.0,
            cancel_label,
        );
        let connect_rect = Rect::new(inner_x + inner_width - 76.0, buttons_y, 76.0, 28.0);
        let connect_pressed = state.pressed.as_ref() == Some(&ControlHit::PasswordConnect);
        let connect_fill = if connect_pressed {
            qt_darker(theme.primary, 1.15)
        } else {
            theme.primary
        };
        painter.fill_rrect(
            connect_rect.x,
            connect_rect.y,
            connect_rect.w,
            connect_rect.h,
            button_radius,
            fade(connect_fill, opacity),
        );
        let connect_label = animated_label_color(
            state,
            "net:pw:connect:label",
            theme.on_primary,
            now,
            opacity,
        );
        painter.draw_text_centered(
            "Connect",
            connect_rect.x + connect_rect.w / 2.0,
            connect_rect.y + connect_rect.h / 2.0,
            12.0,
            connect_label,
        );
    }
    if let Some(list_top) = plan.list_y {
        let list_top = origin_y + list_top;
        let list_x = inner_x;
        let list_width = inner_width;
        let clip_top = list_top.max(target.y);
        let clip_bottom = (list_top + plan.list_h).min(target.y + rect.h);
        if clip_bottom > clip_top {
            painter.set_clip_rounded(
                (list_x * s).round(),
                (clip_top * s).round(),
                (list_width * s).round().max(1.0),
                ((clip_bottom - clip_top) * s).round().max(1.0),
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
            );
            for (index, network) in daemon.net_networks.iter().enumerate() {
                let row_y = list_top + index as f32 * 30.0 - layout.net_scroll;
                if row_y + 28.0 <= clip_top || row_y >= clip_bottom {
                    continue;
                }
                let row = Rect::new(list_x, row_y, list_width, 28.0);
                draw_network_row(painter, daemon, state, theme, network, row, now, opacity);
            }
        }
        painter.set_clip_rounded(
            clip_x,
            clip_y,
            clip_w,
            clip_h,
            clip_x,
            clip_y,
            clip_w,
            clip_h,
            clip_r,
        );
    }
    if let Some(empty_top) = plan.empty_y {
        let text = if !daemon.net_wifi_present {
            "No Wi-Fi device"
        } else if daemon.net_scanning {
            "Scanning..."
        } else {
            "No networks found"
        };
        let empty_color = animated_label_color(
            state,
            "net:empty:label",
            theme.on_surface_variant,
            now,
            opacity,
        );
        painter.draw_text_centered(
            text,
            inner_x + inner_width / 2.0,
            origin_y + empty_top + LABEL_HEIGHTS / 2.0,
            11.0,
            empty_color,
        );
    }
    let eth_title_color = animated_label_color(
        state,
        "net:eth:label",
        theme.on_surface_variant,
        now,
        opacity,
    );
    painter.draw_text_left(
        "Ethernet",
        inner_x,
        origin_y + plan.eth_label_y + LABEL_HEIGHTS / 2.0,
        11.0,
        eth_title_color,
    );
    for (index, device) in daemon
        .net_eth
        .iter()
        .filter(|device| eth_connected(&device.state))
        .enumerate()
    {
        let Some(row_top) = plan.eth_row_ys.get(index).copied() else {
            continue;
        };
        let row_y = origin_y + row_top;
        let row_rect = Rect::new(inner_x, row_y, inner_width, 34.0);
        let row_radius = control_radius(theme, row_rect.w, row_rect.h);
        painter.fill_rrect(
            row_rect.x,
            row_rect.y,
            row_rect.w,
            row_rect.h,
            row_radius,
            fade(blend(theme.on_surface, 0.04), opacity),
        );
        let active = eth_checked(daemon, &device.name);
        let usable = eth_usable(&device.state);
        let state_label = if active {
            "Connected"
        } else if device.state == "unavailable" {
            "Unavailable"
        } else if device.state == "unmanaged" {
            "Unmanaged"
        } else {
            "Disconnected"
        };
        let mid_y = row_y + row_rect.h / 2.0;
        painter.draw_material_icon(
            "network-wired",
            inner_x + 10.0 + 7.5,
            mid_y,
            15.0,
            if active { accent } else { muted },
        );
        let text_x = inner_x + 10.0 + 15.0 + 8.0;
        let text_width = (inner_right - 4.0 - 52.0 - 8.0 - text_x).max(0.0);
        if text_width > 0.0 {
            let name_color = animated_label_color(
                state,
                &format!("net:eth:{}:name", device.name),
                theme.on_surface,
                now,
                opacity,
            );
            let state_color = animated_label_color(
                state,
                &format!("net:eth:{}:state", device.name),
                theme.on_surface_variant,
                now,
                opacity,
            );
            painter.draw_text_elided(
                &device.name,
                text_x,
                row_y + 11.5,
                12.0,
                name_color,
                text_width,
            );
            painter.draw_text_elided(
                state_label,
                text_x,
                row_y + 24.5,
                10.0,
                state_color,
                text_width,
            );
        }
        let toggle_rect = Rect::new(inner_right - 4.0 - 52.0, row_y + 2.0, 52.0, 30.0);
        draw_eth_toggle(
            painter,
            state,
            theme,
            &ControlHit::EthernetToggle(device.name.clone()),
            toggle_rect,
            active,
            usable,
            scale,
            now,
            opacity,
        );
    }
    if let Some(eth_empty_top) = plan.eth_empty_y {
        let empty_color = animated_label_color(
            state,
            "net:eth:empty",
            theme.on_surface_variant,
            now,
            opacity,
        );
        painter.draw_text_centered(
            "No Ethernet connected",
            inner_x + inner_width / 2.0,
            origin_y + eth_empty_top + LABEL_HEIGHTS / 2.0,
            11.0,
            empty_color,
        );
    }
    painter.clear_clip();
    painter.clear_offset();
}

pub fn draw_control_center(
    daemon: &DaemonState,
    state: &mut ControlCenter,
    theme: &Theme,
    fonts: &Fonts,
    icons: &mut IconCache,
    screen_height: f32,
    scale: f32,
    now: Instant,
    reuse: Option<Pixmap>,
) -> (Pixmap, ControlLayout) {
    draw_control_center_with_max_height(
        daemon,
        state,
        theme,
        fonts,
        icons,
        screen_height,
        scale,
        None,
        now,
        reuse,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn draw_control_center_with_max_height(
    daemon: &DaemonState,
    state: &mut ControlCenter,
    theme: &Theme,
    fonts: &Fonts,
    icons: &mut IconCache,
    screen_height: f32,
    scale: f32,
    max_card_height: Option<f32>,
    now: Instant,
    reuse: Option<Pixmap>,
) -> (Pixmap, ControlLayout) {
    let layout = state.prepare_layout_with_max_height(
        daemon,
        screen_height,
        scale,
        max_card_height,
        now,
    );
    state.update_connecting(&daemon.net_connecting, now);
    state.update_tile_transitions(daemon, &layout, now);
    let s = scale.max(0.01);
    let pw = (layout.card_width * s).round().max(1.0) as u32;
    let ph = (layout.card_height * s).round().max(1.0) as u32;
    let mut pixmap = match reuse {
        Some(pixmap) if pixmap.width() == pw && pixmap.height() == ph => pixmap,
        _ => Pixmap::new(pw, ph).unwrap_or_else(|| Pixmap::new(1, 1).unwrap()),
    };
    pixmap.fill(tiny_skia::Color::TRANSPARENT);
    let mut painter = Painter::new(pixmap, scale, fonts, icons);
    let radius = theme.shape_extra_large();
    let surface = Color {
        a: (theme.surface_container_low.a as f32 * theme.surface_alpha())
            .round()
            .clamp(0.0, 255.0) as u8,
        ..theme.surface_container_low
    };
    painter.fill_rrect(
        0.0,
        0.0,
        layout.card_width,
        layout.card_height,
        radius,
        surface,
    );
    painter.stroke_rrect(
        0.0,
        0.0,
        layout.card_width,
        layout.card_height,
        radius,
        1.0 / s,
        theme.primary,
    );
    let card_w_px = pw as f32;
    let card_h_px = ph as f32;
    let card_r_px = (radius * s).round().max(0.0);
    set_content_clip(
        &mut painter,
        &layout,
        card_w_px,
        card_h_px,
        card_r_px,
        scale,
        f32::NEG_INFINITY,
        f32::INFINITY,
    );
    draw_control_header(&mut painter, state, theme, &layout, now);
    draw_audio_rows(&mut painter, daemon, state, theme, &layout, scale, now);
    draw_app_volume(
        &mut painter,
        daemon,
        state,
        theme,
        &layout,
        scale,
        card_w_px,
        card_h_px,
        card_r_px,
        now,
    );
    draw_tile_grid(&mut painter, state, theme, &layout, scale, now);
    draw_unused_tiles(
        &mut painter,
        daemon,
        state,
        theme,
        &layout,
        scale,
        card_w_px,
        card_h_px,
        card_r_px,
        now,
    );
    draw_network(
        &mut painter,
        daemon,
        state,
        theme,
        &layout,
        scale,
        card_w_px,
        card_h_px,
        card_r_px,
        now,
    );
    painter.clear_clip();
    let pixmap = painter.into_pixmap();
    (pixmap, layout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bar::model::{AudioStream, EthDevice};
    use serde_json::json;

    fn daemon() -> DaemonState {
        DaemonState::default()
    }

    fn tiles(items: &[(&str, u8, i64)]) -> Vec<Tile> {
        items
            .iter()
            .map(|(id, span, slot)| Tile {
                id: TileId::parse(id).unwrap(),
                span: *span,
                slot: *slot,
            })
            .collect()
    }

    fn wifi(ssid: &str, sig: i32, secure: bool, active: bool) -> WifiNetwork {
        WifiNetwork {
            ssid: ssid.to_string(),
            sig,
            secure,
            active,
        }
    }

    fn eth(name: &str, state: &str) -> EthDevice {
        EthDevice {
            name: name.to_string(),
            state: state.to_string(),
        }
    }

    fn stream(id: i64, name: &str, level: f64, muted: bool) -> AudioStream {
        AudioStream {
            id,
            name: name.to_string(),
            level,
            muted,
        }
    }

    fn approx(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 0.01,
            "expected {expected}, got {actual}"
        );
    }

    fn assert_rect(rect: Rect, x: f32, y: f32, w: f32, h: f32) {
        approx(rect.x, x);
        approx(rect.y, y);
        approx(rect.w, w);
        approx(rect.h, h);
    }

    fn only_message(outcome: &ActionOutcome) -> &Value {
        assert_eq!(outcome.messages.len(), 1);
        &outcome.messages[0]
    }

    #[test]
    fn tile_ids_round_trip() {
        for id in TileId::ALL {
            assert_eq!(TileId::parse(id.as_str()), Some(id));
        }
        assert_eq!(TileId::ALL.len(), 10);
        assert_eq!(TileId::parse("missing"), None);
    }

    #[test]
    fn default_tiles_match_initial_layout() {
        assert_eq!(
            default_tiles(),
            tiles(&[("wifi", 2, 0), ("bluetooth", 1, 2)])
        );
    }

    #[test]
    fn tile_slots_and_slot_coordinates() {
        assert_eq!(slot_col(-1), 0);
        assert_eq!(slot_row(-1), 0);
        assert_eq!(slot_col(7), 3);
        assert_eq!(slot_row(7), 1);
        assert_eq!(
            tile_slots(&Tile { id: TileId::Wifi, span: 2, slot: 0 }),
            vec![0, 1]
        );
        assert_eq!(
            tile_slots(&Tile { id: TileId::Wifi, span: 2, slot: 3 }),
            Vec::<usize>::new()
        );
        assert_eq!(
            tile_slots(&Tile { id: TileId::Dnd, span: 1, slot: -1 }),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn sanitize_tiles_filters_clamps_and_places() {
        let value = json!([
            null,
            {"id": "unknown", "span": 2, "slot": 0},
            {"id": "wifi", "span": 2, "slot": 0},
            {"id": "wifi", "span": 1, "slot": 4},
            {"id": "bluetooth", "span": 9, "slot": "2"},
            {"id": "darkMode", "span": "2", "slot": 3},
            {"id": "dnd", "slot": 1},
            {"id": "performance", "span": 1, "slot": -2}
        ]);
        let result = sanitize_tiles(&value);
        assert_eq!(
            result,
            tiles(&[
                ("wifi", 2, 0),
                ("bluetooth", 1, 2),
                ("darkMode", 2, 4),
                ("dnd", 1, 3),
                ("performance", 1, 6),
            ])
        );
        assert!(sanitize_tiles(&json!({"id": "wifi"})).is_empty());
    }

    #[test]
    fn find_free_slot_skips_span_two_column_overflow() {
        let taken: HashSet<usize> = [0, 1, 2, 3].into_iter().collect();
        let tile = Tile { id: TileId::Wifi, span: 2, slot: 0 };
        assert_eq!(find_free_slot(&tile, &taken, 0), 4);
        let taken: HashSet<usize> = [4, 5].into_iter().collect();
        assert_eq!(find_free_slot(&tile, &taken, 4), 6);
        let taken: HashSet<usize> = HashSet::new();
        assert_eq!(find_free_slot(&tile, &taken, -5), 0);
    }

    #[test]
    fn add_tile_appends_after_highest_occupied_slot() {
        let mut list = tiles(&[("wifi", 2, 0), ("bluetooth", 1, 2)]);
        assert!(add_tile(&mut list, TileId::Performance));
        assert_eq!(list[2], Tile { id: TileId::Performance, span: 1, slot: 3 });
        assert!(!add_tile(&mut list, TileId::Wifi));
        assert_eq!(list.len(), 3);
        let mut sparse = tiles(&[("dnd", 1, 5)]);
        assert!(add_tile(&mut sparse, TileId::DarkMode));
        assert_eq!(sparse[1].slot, 6);
    }

    #[test]
    fn remove_tile_removes_only_present_tile() {
        let mut list = default_tiles();
        assert!(remove_tile(&mut list, TileId::Bluetooth));
        assert_eq!(list, tiles(&[("wifi", 2, 0)]));
        assert!(!remove_tile(&mut list, TileId::Bluetooth));
    }

    #[test]
    fn set_tile_span_expands_shrinks_shifts_and_falls_back() {
        let mut list = default_tiles();
        assert!(!set_tile_span(&mut list, TileId::Wifi, 2));
        assert!(!set_tile_span(&mut list, TileId::Dnd, 2));
        assert!(set_tile_span(&mut list, TileId::Wifi, 1));
        assert_eq!(list[0], Tile { id: TileId::Wifi, span: 1, slot: 0 });
        assert!(set_tile_span(&mut list, TileId::Wifi, 2));
        assert_eq!(list[0], Tile { id: TileId::Wifi, span: 2, slot: 0 });

        let mut shift = tiles(&[("darkMode", 2, 0), ("dnd", 1, 3)]);
        assert!(set_tile_span(&mut shift, TileId::Dnd, 2));
        assert_eq!(shift[1], Tile { id: TileId::Dnd, span: 2, slot: 2 });

        let mut fallback = tiles(&[("darkMode", 2, 1), ("dnd", 1, 3)]);
        assert!(set_tile_span(&mut fallback, TileId::Dnd, 2));
        assert_eq!(fallback[1], Tile { id: TileId::Dnd, span: 2, slot: 4 });

        let mut clamp = tiles(&[("dnd", 2, 0)]);
        assert!(set_tile_span(&mut clamp, TileId::Dnd, 7));
        assert_eq!(clamp[0], Tile { id: TileId::Dnd, span: 1, slot: 0 });
    }

    #[test]
    fn move_tile_to_moves_directly_and_swaps_when_possible() {
        let mut list = default_tiles();
        assert!(move_tile_to(&mut list, TileId::Bluetooth, 3));
        assert_eq!(list[1].slot, 3);

        let mut swap = default_tiles();
        assert!(move_tile_to(&mut swap, TileId::Bluetooth, 1));
        assert_eq!(
            swap,
            tiles(&[("wifi", 2, 2), ("bluetooth", 1, 0)])
        );

        let mut blocked = tiles(&[("bluetooth", 1, 3), ("wifi", 2, 1)]);
        assert!(!move_tile_to(&mut blocked, TileId::Bluetooth, 1));
        assert_eq!(
            blocked,
            tiles(&[("bluetooth", 1, 3), ("wifi", 2, 1)])
        );

        let mut alone = tiles(&[("wifi", 2, 0)]);
        assert!(!move_tile_to(&mut alone, TileId::Wifi, 3));
        assert!(!move_tile_to(&mut alone, TileId::Wifi, -1));
        assert!(!move_tile_to(&mut alone, TileId::Wifi, 0));
        assert!(!move_tile_to(&mut alone, TileId::Dnd, 4));
    }

    #[test]
    fn drag_threshold_and_target_slot_follow_rounding_rules() {
        assert!(!drag_passed_threshold(5.0, 3.0));
        assert!(drag_passed_threshold(6.0, 0.0));
        assert!(drag_passed_threshold(0.0, -6.0));

        let single = Tile { id: TileId::Dnd, span: 1, slot: 2 };
        let step = 83.5;
        assert_eq!(tile_drag_target_slot(&single, 0.0, 0.0, 73.5, 10.0), 2);
        assert_eq!(tile_drag_target_slot(&single, step * 0.5, 0.0, 73.5, 10.0), 3);
        assert_eq!(tile_drag_target_slot(&single, 1000.0, 0.0, 73.5, 10.0), 3);
        assert_eq!(tile_drag_target_slot(&single, -1000.0, 0.0, 73.5, 10.0), 0);
        assert_eq!(tile_drag_target_slot(&single, 0.0, step * 1.4, 73.5, 10.0), 6);
        assert_eq!(tile_drag_target_slot(&single, 0.0, -step * 3.0, 73.5, 10.0), 2);

        let wide = Tile { id: TileId::Wifi, span: 2, slot: 0 };
        assert_eq!(tile_drag_target_slot(&wide, step * 0.5, 0.0, 73.5, 10.0), 1);
        assert_eq!(tile_drag_target_slot(&wide, step * 10.0, 0.0, 73.5, 10.0), 2);
        assert_eq!(tile_drag_target_slot(&wide, 0.0, 0.0, 0.0, 0.0), 0);
        let invalid = Tile { id: TileId::Dnd, span: 1, slot: -3 };
        assert_eq!(tile_drag_target_slot(&invalid, 0.0, 0.0, 73.5, 10.0), -1);
    }

    #[test]
    fn tiles_serialize_and_persist_with_expected_operation() {
        let list = default_tiles();
        assert_eq!(
            tiles_to_json(&list),
            json!([
                {"id": "wifi", "span": 2, "slot": 0},
                {"id": "bluetooth", "span": 1, "slot": 2}
            ])
        );
        assert_eq!(
            tiles_persist_message(&list),
            json!({
                "op": "settings.store.set",
                "section": "quickSettings",
                "key": "tiles",
                "value": [
                    {"id": "wifi", "span": 2, "slot": 0},
                    {"id": "bluetooth", "span": 1, "slot": 2}
                ]
            })
        );
    }

    #[test]
    fn control_center_tracks_and_ends_tile_drag() {
        let mut center = ControlCenter::default();
        center.begin_tile_drag(TileId::Bluetooth, 100.0, 120.0);
        assert_eq!(center.drag_tile, Some(TileId::Bluetooth));
        assert_eq!(center.drag_target_slot, 2);
        let step = 73.5 + 10.0;
        center.update_tile_drag(100.0 + step, 120.0, 73.5, 10.0);
        assert_eq!(center.drag_target_slot, 3);
        assert_eq!(center.drag_offset(), (step, 0.0));
        assert!(center.end_tile_drag());
        assert_eq!(center.drag_tile, None);
        assert_eq!(center.drag_target_slot, -1);
        assert_eq!(center.drag_offset(), (0.0, 0.0));
        assert_eq!(tile_index(&center.tiles, TileId::Bluetooth), Some(1));
        assert_eq!(center.tiles[1].slot, 3);

        center.begin_tile_drag(TileId::Bluetooth, 10.0, 10.0);
        center.update_tile_drag(30.0, 15.0, 73.5, 10.0);
        center.cancel_tile_drag();
        assert_eq!(center.drag_tile, None);
        assert_eq!(center.drag_offset(), (0.0, 0.0));
        assert!(!center.end_tile_drag());
        center.begin_tile_drag(TileId::Wifi, 0.0, 0.0);
        assert!(!center.end_tile_drag());
        center.begin_tile_drag(TileId::Performance, 1.0, 2.0);
        assert_eq!(center.drag_tile, None);
    }

    #[test]
    fn control_center_loads_and_persists_tiles() {
        let mut center = ControlCenter::default();
        assert!(!center.load_tiles(&json!({})));
        assert!(!center.load_tiles(&json!({"quickSettings": {"tiles": "bad"}})));
        assert_eq!(center.tiles, default_tiles());
        assert!(center.load_tiles(&json!({
            "quickSettings": {
                "tiles": [
                    {"id": "wifi", "span": 1, "slot": 0},
                    {"id": "dnd", "span": 2, "slot": 3}
                ]
            }
        })));
        assert_eq!(
            center.tiles,
            tiles(&[("wifi", 1, 0), ("dnd", 2, 1)])
        );
        let saved = center.tiles.clone();
        assert!(!center.load_tiles(&json!({
            "quickSettings": {"tiles": tiles_to_json(&saved)}
        })));
        assert_eq!(
            center.persist_tiles_message(),
            tiles_persist_message(&center.tiles)
        );
        assert_eq!(center.tile_span(TileId::Dnd), 2);
        assert_eq!(center.tile_span(TileId::Bluetooth), 1);
        assert!(center.unused_tiles().contains(&TileId::Bluetooth));
        assert!(!center.unused_tiles().contains(&TileId::Wifi));
        assert!(center.add_tile(TileId::Bluetooth));
        assert!(!center.add_tile(TileId::Bluetooth));
        assert!(center.remove_tile(TileId::Bluetooth));
        assert!(center.set_tile_span(TileId::Dnd, 1));
        assert!(center.move_tile_to(TileId::Dnd, 2));
    }

    #[test]
    fn control_center_resets_expansions_and_editing() {
        let mut center = ControlCenter::default();
        center.volume_expanded = true;
        center.net_expanded = true;
        center.password_for = "Home".to_string();
        center.password_input = "secret".to_string();
        center.editing = true;
        center.scroll = 25.0;
        center.net_scroll = 15.0;
        center.begin_tile_drag(TileId::Bluetooth, 1.0, 2.0);
        center.set_active(true);
        assert!(center.active);
        assert!(!center.volume_expanded);
        assert!(!center.net_expanded);
        assert!(center.password_for.is_empty());
        assert!(center.password_input.is_empty());
        assert!(!center.editing);
        assert_eq!(center.scroll, 0.0);
        assert_eq!(center.net_scroll, 0.0);
        assert_eq!(center.drag_tile, None);

        center.net_expanded = true;
        center.volume_expanded = true;
        center.editing = true;
        center.begin_tile_drag(TileId::Bluetooth, 0.0, 0.0);
        center.toggle_editing();
        assert!(!center.editing);
        assert!(center.net_expanded);
        assert_eq!(center.drag_tile, None);
        center.toggle_editing();
        assert!(center.editing);
        assert!(!center.net_expanded);
        center.net_expanded = true;
        center.toggle_editing();
        assert!(center.net_expanded);

        center.net_expanded = true;
        center.close_network_panel();
        assert!(!center.net_expanded);

        center.volume_expanded = true;
        center.net_expanded = true;
        let mut state = daemon();
        state.audio.streams.push(stream(1, "App", 0.5, false));
        state.net_wifi_present = true;
        state.net_eth.push(eth("eth0", "connected"));
        center.sync_from_daemon(&state);
        assert!(center.volume_expanded);
        assert!(center.net_expanded);
        assert!(center.has_audio_streams(&state));
        center.sync_from_daemon(&daemon());
        assert!(!center.volume_expanded);
        assert!(center.net_expanded);
        assert!(!center.has_audio_streams(&daemon()));
        center.set_active(false);
        assert!(!center.active);
        center.set_active(true);
        assert!(center.active);
    }

    #[test]
    fn network_circle_and_body_clicks_match_toggle_rules() {
        let mut center = ControlCenter::default();
        let mut state = daemon();
        state.net_wifi_present = true;
        state.net_radio = "disabled".to_string();
        center.net_expanded = true;
        assert_eq!(
            center.network_circle_click(&state),
            Some(json!({"op": "net.toggleWifi", "on": true}))
        );
        assert!(center.net_expanded);

        state.net_radio = "enabled".to_string();
        assert_eq!(
            center.network_circle_click(&state),
            Some(json!({"op": "net.toggleWifi", "on": false}))
        );
        assert!(!center.net_expanded);

        state.net_radio = "disabled".to_string();
        center.net_expanded = false;
        assert_eq!(
            center.network_body_click(&state),
            Some(json!({"op": "net.toggleWifi", "on": true}))
        );
        assert!(center.net_expanded);
        state.net_radio = "enabled".to_string();
        assert_eq!(center.network_body_click(&state), None);
        assert!(!center.net_expanded);

        let mut wired = daemon();
        center.net_expanded = false;
        assert_eq!(center.network_circle_click(&wired), None);
        assert!(center.net_expanded);
        assert_eq!(center.network_body_click(&wired), None);
        assert!(!center.net_expanded);
        wired.net_wifi_present = true;
        wired.net_wifi_pending = "on".to_string();
        assert_eq!(
            center.network_circle_click(&wired),
            Some(json!({"op": "net.toggleWifi", "on": false}))
        );
    }

    #[test]
    fn presentation_matches_daemon_state() {
        let mut state = daemon();
        let wifi = tile_presentation(TileId::Wifi, &state);
        assert_eq!(wifi.label, "Ethernet");
        assert_eq!(wifi.icon, "network-wired");
        assert!(!wifi.checked);
        assert!(wifi.interactive);

        state.net_eth.push(eth("eth0", "connected"));
        let wifi = tile_presentation(TileId::Wifi, &state);
        assert!(wifi.checked);

        state.net_wifi_present = true;
        state.net_radio = "enabled".to_string();
        state.net_kind = "wifi".to_string();
        state.net_sig = 60;
        let wifi = tile_presentation(TileId::Wifi, &state);
        assert_eq!(wifi.label, "Wi-Fi");
        assert_eq!(wifi.icon, "wifi-good");
        assert!(wifi.checked);

        state.net_radio = "disabled".to_string();
        let wifi = tile_presentation(TileId::Wifi, &state);
        assert_eq!(wifi.icon, "wifi-off");
        assert!(!wifi.checked);

        state.net_wifi_pending = "on".to_string();
        let wifi = tile_presentation(TileId::Wifi, &state);
        assert_eq!(wifi.icon, "wifi-good");
        assert!(wifi.checked);

        state.net_wifi_pending = "off".to_string();
        state.net_radio = "enabled".to_string();
        let wifi = tile_presentation(TileId::Wifi, &state);
        assert_eq!(wifi.icon, "wifi-off");
        assert!(!wifi.checked);

        state.net_wifi_pending.clear();
        state.net_kind = "eth".to_string();
        assert_eq!(tile_presentation(TileId::Wifi, &state).icon, "network-wired");

        let bt = tile_presentation(TileId::Bluetooth, &state);
        assert_eq!(bt.label, "Bluetooth");
        assert_eq!(bt.icon, "bluetooth-off");
        assert!(!bt.checked);
        assert!(!bt.interactive);

        state.bluetooth.available = true;
        state.bluetooth.enabled = false;
        let bt = tile_presentation(TileId::Bluetooth, &state);
        assert_eq!(bt.icon, "bluetooth-off");
        assert!(!bt.checked);
        assert!(bt.interactive);

        state.bluetooth.enabled = true;
        let bt = tile_presentation(TileId::Bluetooth, &state);
        assert_eq!(bt.icon, "bluetooth");
        assert!(bt.checked);

        state.perf_mode = "performance".to_string();
        let perf = tile_presentation(TileId::Performance, &state);
        assert_eq!(perf.label, "Performance");
        assert_eq!(perf.icon, "cpu");
        assert!(perf.checked);
        assert!(perf.interactive);

        state.perf_mode = "power-saver".to_string();
        let perf = tile_presentation(TileId::Performance, &state);
        assert_eq!(perf.label, "Power Saver");
        assert_eq!(perf.icon, "hibernate");

        state.perf_mode = "balanced".to_string();
        let perf = tile_presentation(TileId::Performance, &state);
        assert_eq!(perf.label, "Balanced");
        assert_eq!(perf.icon, "tune");

        state.notif_dnd = true;
        let dnd = tile_presentation(TileId::Dnd, &state);
        assert_eq!(dnd.label, "Do Not Disturb");
        assert_eq!(dnd.icon, "do-not-disturb-on");
        assert!(dnd.checked);
        assert!(dnd.interactive);

        state.theme.dark = true;
        let dark = tile_presentation(TileId::DarkMode, &state);
        assert_eq!(dark.label, "Dark Mode");
        assert_eq!(dark.icon, "dark-mode");
        assert!(dark.checked);
        state.theme.dark = false;
        let dark = tile_presentation(TileId::DarkMode, &state);
        assert_eq!(dark.icon, "light-mode");
        assert!(!dark.checked);

        state.rgb_available = false;
        state.rgb_enabled = true;
        let rgb = tile_presentation(TileId::StaticRgb, &state);
        assert_eq!(rgb.label, "Static Colors");
        assert_eq!(rgb.icon, "brightness");
        assert!(rgb.checked);
        assert!(!rgb.interactive);
        state.rgb_available = true;
        assert!(tile_presentation(TileId::StaticRgb, &state).interactive);

        state.theme.transparent = true;
        let transparency = tile_presentation(TileId::Transparency, &state);
        assert_eq!(transparency.label, "Transparency");
        assert_eq!(transparency.icon, "opacity");
        assert!(transparency.checked);
        assert!(transparency.interactive);

        state.wallpaper_pause_mode = "off".to_string();
        let pause = tile_presentation(TileId::PauseWallpaper, &state);
        assert_eq!(pause.label, "Pause Wallpaper");
        assert_eq!(pause.icon, "player-play");
        assert!(!pause.checked);
        state.wallpaper_pause_mode = "window".to_string();
        let pause = tile_presentation(TileId::PauseWallpaper, &state);
        assert_eq!(pause.icon, "player-pause");
        assert!(pause.checked);

        state.vis_available = false;
        state.vis_topbar = true;
        let vis = tile_presentation(TileId::Visualizer, &state);
        assert_eq!(vis.label, "Visualizer");
        assert_eq!(vis.icon, "equalizer");
        assert!(vis.checked);
        assert!(!vis.interactive);
        state.vis_available = true;
        assert!(tile_presentation(TileId::Visualizer, &state).interactive);

        state.idle_stay_awake = true;
        let awake = tile_presentation(TileId::StayAwake, &state);
        assert_eq!(awake.label, "Stay Awake");
        assert_eq!(awake.icon, "coffee");
        assert!(awake.checked);
        assert!(awake.interactive);
        state.idle_stay_awake = false;
        assert_eq!(tile_presentation(TileId::StayAwake, &state).icon, "coffee-off");

        assert_eq!(tile_label(TileId::Dnd, &state), "Do Not Disturb");
        assert_eq!(tile_icon(TileId::Visualizer, &state), "equalizer");
        assert_eq!(
            tile_presentation(TileId::DarkMode, &state).checked,
            state.theme.dark
        );
        assert!(tile_interactive(TileId::Bluetooth, &state));
    }

    #[test]
    fn control_center_icons_are_mapped() {
        use crate::bar::icons::material_codepoint;

        let mut state = daemon();
        let mut names: Vec<&str> = vec![
            "settings",
            "edit",
            "check",
            "shutdown",
            "expand_more",
            "refresh",
            "close",
            "pan-up",
            "trash",
            "lock",
            "wifi-lock",
            "remove",
            "expand_content",
            "collapse_content",
        ];
        for id in [
            TileId::Wifi,
            TileId::Bluetooth,
            TileId::Performance,
            TileId::Dnd,
            TileId::DarkMode,
            TileId::StaticRgb,
            TileId::Transparency,
            TileId::PauseWallpaper,
            TileId::Visualizer,
            TileId::StayAwake,
        ] {
            for mode in 0..4 {
                match id {
                    TileId::Wifi => {
                        state.net_wifi_present = mode != 0;
                        state.net_kind = if mode >= 2 { "eth" } else { "wifi" }.to_string();
                        state.net_radio = if mode == 1 { "disabled" } else { "enabled" }.to_string();
                        state.net_sig = mode * 25;
                    }
                    TileId::Bluetooth => {
                        state.bluetooth.available = mode % 2 == 0;
                        state.bluetooth.enabled = mode >= 2;
                    }
                    TileId::Performance => {
                        state.perf_mode = match mode {
                            0 => "balanced",
                            1 => "performance",
                            2 => "power-saver",
                            _ => "balanced",
                        }
                        .to_string();
                    }
                    TileId::Dnd => state.notif_dnd = mode % 2 == 0,
                    TileId::DarkMode => state.theme.dark = mode % 2 == 0,
                    TileId::StaticRgb => {
                        state.rgb_available = mode % 2 == 1;
                        state.rgb_enabled = mode >= 2;
                    }
                    TileId::Transparency => state.theme.transparent = mode % 2 == 0,
                    TileId::PauseWallpaper => {
                        state.wallpaper_pause_mode = if mode % 2 == 0 {
                            "off"
                        } else {
                            "fullscreen"
                        }
                        .to_string();
                    }
                    TileId::Visualizer => {
                        state.vis_available = mode % 2 == 1;
                        state.vis_topbar = mode >= 2;
                    }
                    TileId::StayAwake => state.idle_stay_awake = mode % 2 == 0,
                }
                names.push(network_icon(&state));
                names.push(tile_icon(id, &state));
            }
        }
        for sig in [0, 20, 40, 60, 80] {
            state.net_wifi_present = true;
            state.net_kind = "wifi".to_string();
            state.net_radio = "enabled".to_string();
            state.net_wifi_pending.clear();
            state.net_sig = sig;
            names.push(network_icon(&state));
        }
        names.push(audio_mic_icon(&state));
        state.audio.mic_muted = true;
        names.push(audio_mic_icon(&state));
        for (level, muted) in [
            (0.0, false),
            (0.31, false),
            (0.65, false),
            (1.0, true),
        ] {
            names.push(stream_icon(level, muted));
        }
        for value in [0.0, 0.25, 1.0] {
            names.push(brightness_icon(value));
        }
        for name in names {
            assert!(
                material_codepoint(name).is_some()
                    || crate::bar::icons::material_symbol_path(name).is_some(),
                "missing control center icon: {name}"
            );
        }
    }

    #[test]
    fn network_and_audio_helpers_cover_boundaries() {
        assert_eq!(wifi_icon(0), "wifi-none");
        assert_eq!(wifi_icon(19), "wifi-none");
        assert_eq!(wifi_icon(20), "wifi-weak");
        assert_eq!(wifi_icon(40), "wifi-ok");
        assert_eq!(wifi_icon(60), "wifi-good");
        assert_eq!(wifi_icon(80), "wifi-excellent");
        assert_eq!(wifi_icon(150), "wifi-excellent");

        let mut state = daemon();
        assert_eq!(perf_mode_name(&state), "Balanced");
        state.perf_mode = "performance".to_string();
        assert_eq!(perf_mode_name(&state), "Performance");
        state.perf_mode = "power-saver".to_string();
        assert_eq!(perf_mode_name(&state), "Power Saver");

        assert_eq!(audio_mic_icon(&state), "mic");
        state.audio.mic_muted = true;
        assert_eq!(audio_mic_icon(&state), "mic-muted");

        assert_eq!(stream_icon(1.0, true), "audio-volume-muted");
        assert_eq!(stream_icon(0.0, false), "audio-volume-low");
        assert_eq!(stream_icon(0.3, false), "audio-volume-low");
        assert_eq!(stream_icon(0.31, false), "audio-volume-medium");
        assert_eq!(stream_icon(0.64, false), "audio-volume-medium");
        assert_eq!(stream_icon(0.65, false), "audio-volume-high");

        assert_eq!(brightness_icon(0.0), "brightness-low");
        assert_eq!(brightness_icon(0.249), "brightness-low");
        assert_eq!(brightness_icon(0.25), "brightness-high");
        assert_eq!(brightness_icon(1.0), "brightness-high");

        assert!(eth_connected("connected"));
        assert!(eth_connected("connected (externally)"));
        assert!(!eth_connected("disconnected"));
        assert!(eth_usable("connected"));
        assert!(!eth_usable("unavailable"));
        assert!(!eth_usable("unmanaged"));

        state.net_eth = vec![
            eth("eth0", "connected"),
            eth("eth1", "disconnected"),
            eth("eth2", "unavailable"),
        ];
        assert!(eth_checked(&state, "eth0"));
        assert!(!eth_checked(&state, "eth1"));
        assert!(!eth_checked(&state, "missing"));
        state.net_eth_pending.insert("eth0".to_string(), false);
        state.net_eth_pending.insert("eth1".to_string(), true);
        assert!(!eth_checked(&state, "eth0"));
        assert!(eth_checked(&state, "eth1"));
        assert!(any_ethernet_connected(&state));
        assert!(ethernet_toggle_message(&state, "eth0")
            == Some(json!({"op": "net.setEthernet", "device": "eth0", "on": true})));
        assert!(ethernet_toggle_message(&state, "eth1")
            == Some(json!({"op": "net.setEthernet", "device": "eth1", "on": false})));
        assert_eq!(ethernet_toggle_message(&state, "eth2"), None);
        assert_eq!(ethernet_toggle_message(&state, "missing"), None);

        state.net_eth_pending.clear();
        assert!(network_checked(&state));
        assert_eq!(network_icon(&state), "network-wired");

        let network = wifi("Cafe", 20, true, false);
        state.net_active_ssid = "Cafe".to_string();
        assert!(network_row_is_active(&state, &network));
        state.net_active_ssid.clear();
        state.net_failed_ssid = "Cafe".to_string();
        assert!(!network_row_is_active(&state, &network));
        assert!(network_row_needs_password(&state, &network));
        state.net_known_ssids.push("Cafe".to_string());
        assert!(network_row_needs_password(&state, &network));
        state.net_failed_ssid.clear();
        assert!(!network_row_needs_password(&state, &network));
        let open = wifi("Open", 50, false, false);
        state.net_failed_ssid = "Open".to_string();
        assert!(!network_row_needs_password(&state, &open));
        let active = wifi("Active", 50, true, true);
        assert!(network_row_is_active(&state, &active));

        assert_eq!(scan_message(&state), None);
        state.net_wifi_present = true;
        state.net_radio = "disabled".to_string();
        assert_eq!(scan_message(&state), None);
        state.net_wifi_pending = "on".to_string();
        assert_eq!(scan_message(&state), Some(json!({"op": "net.scan"})));
        state.net_wifi_pending.clear();
        state.net_radio = "enabled".to_string();
        assert_eq!(scan_message(&state), Some(json!({"op": "net.scan"})));
    }

    #[test]
    fn connect_forget_and_toggle_messages_are_gated() {
        let mut state = daemon();
        assert_eq!(
            wifi_toggle_message(&state),
            json!({"op": "net.toggleWifi", "on": true})
        );
        state.net_radio = "enabled".to_string();
        assert_eq!(
            wifi_toggle_message(&state),
            json!({"op": "net.toggleWifi", "on": false})
        );

        assert_eq!(connect_message(&state, "", ""), None);
        assert_eq!(
            connect_message(&state, "Home", "pw"),
            Some(json!({"op": "net.connect", "ssid": "Home", "password": "pw"}))
        );
        state.net_connecting = "Other".to_string();
        assert_eq!(connect_message(&state, "Home", ""), None);
        state.net_connecting.clear();
        state.net_active_ssid = "Home".to_string();
        assert_eq!(connect_message(&state, "Home", ""), None);
        state.net_active_ssid.clear();
        state.net_networks = vec![wifi("Home", 50, true, true)];
        assert_eq!(connect_message(&state, "Home", ""), None);

        state.net_known_ssids = vec!["Home".to_string()];
        assert_eq!(
            forget_message(&state, "Home"),
            Some(json!({"op": "net.forget", "ssid": "Home"}))
        );
        assert_eq!(forget_message(&state, "Other"), None);

        state.net_eth = vec![eth("eth0", "connected"), eth("eth1", "unmanaged")];
        state.net_eth_pending.insert("eth0".to_string(), false);
        assert_eq!(ethernet_toggle_message(&state, "eth0"), Some(json!({
            "op": "net.setEthernet",
            "device": "eth0",
            "on": true
        })));
        assert_eq!(ethernet_toggle_message(&state, "eth1"), None);
    }

    #[test]
    fn disconnect_message_requires_active_wifi_connection() {
        let mut state = daemon();
        assert_eq!(disconnect_message(&state, "Home"), None);
        state.net_wifi_present = true;
        state.net_active_ssid = "Home".to_string();
        assert_eq!(
            disconnect_message(&state, "Home"),
            Some(json!({"op": "net.disconnect", "ssid": "Home"}))
        );
        assert_eq!(disconnect_message(&state, ""), None);
        assert_eq!(disconnect_message(&state, "Other"), None);
        state.net_connecting = "Other".to_string();
        assert_eq!(disconnect_message(&state, "Home"), None);
        state.net_connecting.clear();
        state.net_active_ssid.clear();
        state.net_networks = vec![wifi("Home", 60, true, true)];
        assert_eq!(
            disconnect_message(&state, "Home"),
            Some(json!({"op": "net.disconnect", "ssid": "Home"}))
        );
    }

    #[test]
    fn tile_toggle_messages_map_to_daemon_operations() {
        let mut state = daemon();
        assert_eq!(tile_toggle_message(TileId::Wifi, &state), None);
        assert_eq!(tile_toggle_message(TileId::Bluetooth, &state), None);
        state.bluetooth.available = true;
        state.bluetooth.enabled = false;
        assert_eq!(
            tile_toggle_message(TileId::Bluetooth, &state),
            Some(json!({"op": "bluetooth.setEnabled", "enabled": true}))
        );
        state.bluetooth.enabled = true;
        assert_eq!(
            tile_toggle_message(TileId::Bluetooth, &state),
            Some(json!({"op": "bluetooth.setEnabled", "enabled": false}))
        );
        assert_eq!(
            tile_toggle_message(TileId::Performance, &state),
            Some(json!({"op": "perf.cycle"}))
        );
        assert_eq!(
            tile_toggle_message(TileId::Dnd, &state),
            Some(json!({"op": "notif.dnd", "value": true}))
        );
        state.notif_dnd = true;
        assert_eq!(
            tile_toggle_message(TileId::Dnd, &state),
            Some(json!({"op": "notif.dnd", "value": false}))
        );
        assert_eq!(
            tile_toggle_message(TileId::DarkMode, &state),
            Some(json!({"op": "theme.setDark", "dark": false}))
        );
        state.theme.dark = false;
        assert_eq!(
            tile_toggle_message(TileId::DarkMode, &state),
            Some(json!({"op": "theme.setDark", "dark": true}))
        );
        assert_eq!(tile_toggle_message(TileId::StaticRgb, &state), None);
        state.rgb_available = true;
        state.rgb_enabled = false;
        assert_eq!(
            tile_toggle_message(TileId::StaticRgb, &state),
            Some(json!({"op": "rgb.setEnabled", "enabled": true}))
        );
        assert_eq!(
            tile_toggle_message(TileId::Transparency, &state),
            Some(json!({"op": "transparency.toggle"}))
        );
        state.wallpaper_pause_mode = "off".to_string();
        assert_eq!(
            tile_toggle_message(TileId::PauseWallpaper, &state),
            Some(json!({"op": "wallpaper.setPauseMode", "mode": "fullscreen"}))
        );
        state.wallpaper_pause_mode = "fullscreen".to_string();
        assert_eq!(
            tile_toggle_message(TileId::PauseWallpaper, &state),
            Some(json!({"op": "wallpaper.setPauseMode", "mode": "off"}))
        );
        assert_eq!(tile_toggle_message(TileId::Visualizer, &state), None);
        state.vis_available = true;
        state.vis_topbar = false;
        assert_eq!(
            tile_toggle_message(TileId::Visualizer, &state),
            Some(json!({"op": "visualizer.setTopbar", "value": true}))
        );
        assert_eq!(
            tile_toggle_message(TileId::StayAwake, &state),
            Some(json!({"op": "idle.setStayAwake", "value": true}))
        );
    }

    #[test]
    fn slider_messages_clamp_and_round() {
        assert_eq!(
            slider_message(ControlSlider::Volume, 0.333),
            json!({"op": "audio.setVol", "value": 33})
        );
        assert_eq!(
            slider_message(ControlSlider::Volume, -5.0),
            json!({"op": "audio.setVol", "value": 0})
        );
        assert_eq!(
            slider_message(ControlSlider::Volume, 5.0),
            json!({"op": "audio.setVol", "value": 100})
        );
        assert_eq!(
            slider_message(ControlSlider::Volume, f32::NAN),
            json!({"op": "audio.setVol", "value": 0})
        );
        assert_eq!(
            slider_message(ControlSlider::Mic, 0.755),
            json!({"op": "audio.setMicVol", "value": 76})
        );
        assert_eq!(
            slider_message(ControlSlider::Brightness, 0.25),
            json!({"op": "brightness.set", "value": 0.25})
        );
        assert_eq!(
            slider_message(ControlSlider::Brightness, 2.0),
            json!({"op": "brightness.set", "value": 1.0})
        );
        assert_eq!(
            slider_message(ControlSlider::Stream(42), 0.75),
            json!({"op": "audio.setStreamVol", "id": 42, "value": 75})
        );
    }

    #[test]
    fn map_action_covers_controls_and_gates_network() {
        let mut state = daemon();
        let outcome = map_action(CardAction::HeaderSettings, &state, Some("DP-1"));
        assert_eq!(
            only_message(&outcome),
            &json!({"op": "ui.settings.openTab", "tab": 0, "screen": "DP-1"})
        );
        assert_eq!(
            only_message(&map_action(CardAction::HeaderSettings, &state, None)),
            &json!({"op": "ui.settings.openTab", "tab": 0, "screen": ""})
        );
        let power = map_action(CardAction::HeaderPower, &state, None);
        assert!(power.spawn_power);
        assert_eq!(only_message(&power), &json!({"op": "ui.control.close"}));

        assert_eq!(
            map_action(CardAction::SliderDrag { delta: 0 }, &state, None),
            ActionOutcome::default()
        );
        assert_eq!(
            only_message(&map_action(CardAction::SliderDrag { delta: -1 }, &state, None)),
            &json!({"op": "ui.control.sliderDrags", "delta": -1})
        );
        assert_eq!(
            only_message(&map_action(CardAction::VolumeMute, &state, None)),
            &json!({"op": "audio.toggleMute"})
        );
        assert_eq!(
            only_message(&map_action(CardAction::MicMute, &state, None)),
            &json!({"op": "audio.toggleMicMute"})
        );
        assert_eq!(
            only_message(&map_action(CardAction::StreamMute { id: 7 }, &state, None)),
            &json!({"op": "audio.toggleStreamMute", "id": 7})
        );
        assert_eq!(
            map_action(CardAction::ToggleTile(TileId::Bluetooth), &state, None),
            ActionOutcome::default()
        );
        state.bluetooth.available = true;
        assert_eq!(
            only_message(&map_action(
                CardAction::ToggleTile(TileId::Bluetooth),
                &state,
                None
            )),
            &json!({"op": "bluetooth.setEnabled", "enabled": true})
        );
        assert_eq!(
            map_action(CardAction::NetworkScan, &state, None),
            ActionOutcome::default()
        );
        state.net_wifi_present = true;
        state.net_radio = "enabled".to_string();
        assert_eq!(
            only_message(&map_action(CardAction::NetworkScan, &state, None)),
            &json!({"op": "net.scan"})
        );
        assert_eq!(
            map_action(
                CardAction::EthernetToggle { device: "eth0".to_string() },
                &state,
                None
            ),
            ActionOutcome::default()
        );
        state.net_eth.push(eth("eth0", "connected"));
        assert_eq!(
            only_message(&map_action(
                CardAction::EthernetToggle { device: "eth0".to_string() },
                &state,
                None
            )),
            &json!({"op": "net.setEthernet", "device": "eth0", "on": false})
        );
    }

    #[test]
    fn password_prompt_editing_submission_and_clearing() {
        let mut state = daemon();
        state.net_wifi_present = true;
        state.net_radio = "enabled".to_string();
        state.net_networks = vec![
            wifi("Open", 50, false, false),
            wifi("Home", 60, true, false),
            wifi("Known", 70, true, false),
            wifi("Bad", 40, true, false),
        ];
        state.net_known_ssids = vec!["Known".to_string(), "Bad".to_string()];
        state.net_failed_ssid = "Bad".to_string();

        let mut center = ControlCenter::default();
        center.password_input = "leftover".to_string();
        assert_eq!(center.click_network_row(&state, "Home"), None);
        assert_eq!(center.password_for, "Home");
        assert!(center.password_input.is_empty());
        center.password_input = "abc".to_string();
        assert_eq!(center.click_network_row(&state, "Bad"), None);
        assert_eq!(center.password_for, "Bad");
        assert!(center.password_input.is_empty());
        assert_eq!(
            center.click_network_row(&state, "Known"),
            Some(json!({"op": "net.connect", "ssid": "Known", "password": ""}))
        );
        assert_eq!(center.password_for, "Bad");
        center.password_for.clear();
        center.password_push('x');
        assert_eq!(center.password_input, "");

        state.net_networks[0].active = true;
        assert_eq!(center.click_network_row(&state, "Open"), None);
        state.net_connecting = "Other".to_string();
        assert_eq!(center.click_network_row(&state, "Home"), None);
        assert_eq!(center.password_for, "");
        state.net_connecting.clear();

        center.password_for = "Home".to_string();
        center.password_input.clear();
        for ch in "secret".chars() {
            center.password_push(ch);
        }
        assert_eq!(center.password_input, "secret");
        assert_eq!(center.password_key(&state, PasswordKey::Backspace), None);
        assert_eq!(center.password_input, "secre");
        assert_eq!(center.password_key(&state, PasswordKey::Escape), None);
        assert_eq!(center.password_for, "");
        assert_eq!(center.password_input, "");

        center.password_for = "Home".to_string();
        center.password_input = "pw".to_string();
        assert_eq!(
            center.password_key(&state, PasswordKey::Enter),
            Some(json!({"op": "net.connect", "ssid": "Home", "password": "pw"}))
        );
        assert_eq!(center.password_for, "");
        assert_eq!(center.password_input, "");
        assert_eq!(center.submit_password(&state), None);

        center.password_for = "Home".to_string();
        center.password_input = "pw".to_string();
        state.net_connecting = "Other".to_string();
        assert_eq!(center.password_key(&state, PasswordKey::Enter), None);
        assert_eq!(center.password_for, "");
        assert_eq!(center.password_input, "");
        state.net_connecting.clear();

        assert_eq!(center.forget_network(&state, "Known"), Some(json!({"op": "net.forget", "ssid": "Known"})));
        assert_eq!(center.forget_network(&state, "Open"), None);
        center.password_for = "Home".to_string();
        center.password_input = "pw".to_string();
        center.password_cancel();
        assert_eq!(center.password_for, "");
        assert_eq!(center.password_input, "");
    }

    #[test]
    fn default_layout_geometry_and_hit_testing() {
        let state = daemon();
        let layout = ControlCenter::default().layout(&state, 900.0, 1.0);
        approx(layout.card_width, 356.0);
        approx(layout.card_height, 238.0);
        approx(layout.margin, 16.0);
        approx(layout.content_width, 324.0);
        approx(layout.content_height, 205.5);
        approx(layout.viewport_height, 206.0);
        approx(layout.max_scroll, 0.0);
        assert!(layout.grid_shown);
        assert!(!layout.app_shown);
        assert!(!layout.unused_shown);
        assert!(!layout.net_shown);
        assert_eq!(layout.empty_slots, vec![3, 4, 5, 6, 7]);
        approx(layout.grid_y, 148.0);

        assert_eq!(
            layout.hit_at(20.0, 20.0),
            Some(ControlHit::Header(HeaderButton::Settings))
        );
        assert_eq!(
            layout.hit_at(60.0, 20.0),
            Some(ControlHit::Header(HeaderButton::Edit))
        );
        assert_eq!(
            layout.hit_at(320.0, 20.0),
            Some(ControlHit::Header(HeaderButton::Power))
        );
        assert_eq!(layout.hit_at(48.0, 20.0), None);
        assert_eq!(layout.hit_at(20.0, 60.0), Some(ControlHit::VolumeMute));
        assert_eq!(layout.hit_at(10.0, 60.0), None);
        assert_eq!(
            layout.hit_at(62.0, 60.0),
            Some(ControlHit::Slider(ControlSlider::Volume))
        );
        assert_eq!(layout.hit_at(320.0, 70.0), None);
        assert_eq!(layout.hit_at(20.0, 110.0), Some(ControlHit::MicMute));
        assert_eq!(
            layout.hit_at(100.0, 110.0),
            Some(ControlHit::Slider(ControlSlider::Mic))
        );
        let volume = layout.slider_rect(ControlSlider::Volume).unwrap();
        assert_rect(volume, 62.0, 56.0, 228.0, 36.0);
        let mic = layout.slider_rect(ControlSlider::Mic).unwrap();
        assert_rect(mic, 62.0, 102.0, 228.0, 36.0);
        assert_eq!(layout.slider_rect(ControlSlider::Brightness), None);
        approx(layout.slider_fraction(ControlSlider::Volume, 62.0).unwrap(), 0.0);
        approx(layout.slider_fraction(ControlSlider::Volume, 176.0).unwrap(), 0.5);
        approx(layout.slider_fraction(ControlSlider::Volume, 500.0).unwrap(), 1.0);
        assert_eq!(layout.slider_fraction(ControlSlider::Brightness, 0.0), None);
        assert_eq!(layout.hit_at(200.0, 180.0), None);

        let wifi_tile = Tile { id: TileId::Wifi, span: 2, slot: 0 };
        assert_rect(layout.tile_rect(&wifi_tile).unwrap(), 16.0, 148.0, 157.0, 73.5);
        let bluetooth_tile = Tile { id: TileId::Bluetooth, span: 1, slot: 2 };
        assert_rect(
            layout.tile_rect(&bluetooth_tile).unwrap(),
            183.0,
            148.0,
            73.5,
            73.5,
        );
        assert_rect(layout.slot_rect(0, 2).unwrap(), 16.0, 148.0, 157.0, 73.5);
        assert_rect(layout.slot_rect(1, 2).unwrap(), 99.5, 148.0, 157.0, 73.5);
        assert_eq!(layout.slot_rect(3, 2), None);
        assert_eq!(layout.slot_rect(-1, 1), None);
    }

    #[test]
    fn layout_scales_dpr_and_caps_height() {
        let layout = ControlCenter::default().layout(&daemon(), 900.0, 1.5);
        approx(layout.card_width, 356.0);
        approx(layout.card_height, 237.333);
        approx(layout.margin, 16.0);
        approx(layout.content_width, 324.0);
        let layout = ControlCenter::default().layout(&daemon(), 300.0, 1.0);
        approx(layout.card_height, 238.0);
        let mut center = ControlCenter::default();
        center.editing = true;
        let layout = center.layout(&daemon(), 300.0, 1.0);
        approx(layout.card_height, 320.0);
        approx(layout.viewport_height, 288.0);
        let layout = ControlCenter::default().layout(&daemon(), 500.0, 1.0);
        assert!(layout.card_height <= 420.0);
        let mut tall = ControlCenter::default();
        tall.editing = true;
        let layout = tall.layout(&daemon(), 500.0, 1.0);
        approx(layout.card_height, 420.0);
    }

    #[test]
    fn tile_hits_follow_presence_and_edit_mode() {
        let mut state = daemon();
        state.bluetooth.available = true;
        let mut center = ControlCenter::default();
        let layout = center.layout(&state, 900.0, 1.0);
        assert_eq!(
            layout.hit_at(200.0, 180.0),
            Some(ControlHit::TileBody(TileId::Bluetooth))
        );
        assert_eq!(
            layout.hit_at(40.0, 180.0),
            Some(ControlHit::TileCircle(TileId::Wifi))
        );
        assert_eq!(
            layout.hit_at(100.0, 180.0),
            Some(ControlHit::TileBody(TileId::Wifi))
        );
        state.bluetooth.available = false;
        let layout = center.layout(&state, 900.0, 1.0);
        assert_eq!(layout.hit_at(200.0, 180.0), None);

        state.net_wifi_present = true;
        state.net_radio = "enabled".to_string();
        state.net_sig = 60;
        let layout = center.layout(&state, 900.0, 1.0);
        assert_eq!(
            layout.hit_at(100.0, 180.0),
            Some(ControlHit::TileBody(TileId::Wifi))
        );
        assert_eq!(
            layout.hit_at(30.0, 170.0),
            Some(ControlHit::TileCircle(TileId::Wifi))
        );
        assert_eq!(layout.hit_at(200.0, 180.0), None);

        center.editing = true;
        let layout = center.layout(&state, 900.0, 1.0);
        approx(layout.content_height, 492.0);
        approx(layout.grid_y, 148.0);
        assert!(layout.unused_shown);
        assert_eq!(
            layout.hit_at(20.0, 150.0),
            Some(ControlHit::TileRemove(TileId::Wifi))
        );
        assert_eq!(
            layout.hit_at(160.0, 205.0),
            Some(ControlHit::TileResize(TileId::Wifi))
        );
        assert_eq!(
            layout.hit_at(100.0, 180.0),
            Some(ControlHit::TileDrag(TileId::Wifi))
        );
        assert_eq!(
            layout.hit_at(190.0, 150.0),
            Some(ControlHit::TileRemove(TileId::Bluetooth))
        );
        assert_eq!(
            layout.hit_at(240.0, 205.0),
            Some(ControlHit::TileResize(TileId::Bluetooth))
        );
        assert_eq!(
            layout.hit_at(220.0, 180.0),
            Some(ControlHit::TileDrag(TileId::Bluetooth))
        );
        assert_eq!(
            layout.hit_at(20.0, 320.0),
            Some(ControlHit::UnusedTile(TileId::Performance))
        );
        assert_eq!(
            layout.hit_at(270.0, 320.0),
            Some(ControlHit::UnusedTile(TileId::StaticRgb))
        );
        assert_eq!(
            layout.hit_at(20.0, 420.0),
            Some(ControlHit::UnusedTile(TileId::Transparency))
        );
        assert_eq!(layout.hit_at(20.0, 400.0), None);

        let (hit, rect) = layout.hit_rect_at(100.0, 180.0).unwrap();
        assert_eq!(hit, ControlHit::TileDrag(TileId::Wifi));
        assert_rect(rect, 16.0, 148.0, 157.0, 73.5);
    }

    #[test]
    fn app_volume_rows_and_stream_controls_layout() {
        let mut state = daemon();
        state.audio.streams = vec![
            stream(7, "Firefox", 0.5, false),
            stream(9, "Music", 0.1, true),
        ];
        let mut center = ControlCenter::default();
        let layout = center.layout(&state, 900.0, 1.0);
        assert!(!layout.app_shown);
        let volume = layout.slider_rect(ControlSlider::Volume).unwrap();
        assert_rect(volume, 62.0, 56.0, 188.0, 36.0);
        let mic = layout.slider_rect(ControlSlider::Mic).unwrap();
        assert_rect(mic, 62.0, 102.0, 188.0, 36.0);
        assert_eq!(layout.hit_at(320.0, 70.0), Some(ControlHit::VolumeExpand));
        approx(layout.content_height, 205.5);

        center.volume_expanded = true;
        let layout = center.layout(&state, 900.0, 1.0);
        assert!(layout.app_shown);
        approx(layout.content_height, 349.5);
        approx(layout.card_height, 382.0);
        assert_eq!(
            layout.hit_at(30.0, 145.0),
            Some(ControlHit::StreamMute(7))
        );
        assert_eq!(
            layout.hit_at(30.0, 195.0),
            Some(ControlHit::StreamMute(9))
        );
        assert_eq!(
            layout.hit_at(100.0, 160.0),
            Some(ControlHit::Slider(ControlSlider::Stream(7)))
        );
        assert_eq!(
            layout.hit_at(100.0, 210.0),
            Some(ControlHit::Slider(ControlSlider::Stream(9)))
        );
        let first = layout.slider_rect(ControlSlider::Stream(7)).unwrap();
        assert_rect(first, 70.0, 148.0, 210.0, 28.0);
        let second = layout.slider_rect(ControlSlider::Stream(9)).unwrap();
        assert_rect(second, 70.0, 198.0, 210.0, 28.0);
        approx(layout.slider_fraction(ControlSlider::Stream(7), 70.0).unwrap(), 0.0);
        approx(layout.slider_fraction(ControlSlider::Stream(7), 175.0).unwrap(), 0.5);

        center.editing = true;
        let layout = center.layout(&state, 900.0, 1.0);
        assert!(!layout.app_shown);
        assert_eq!(layout.slider_rect(ControlSlider::Stream(7)), None);
        assert_eq!(layout.hit_at(320.0, 70.0), Some(ControlHit::VolumeExpand));
        center.volume_expanded = false;
        center.editing = false;
        state.audio.streams.clear();
        let layout = center.layout(&state, 900.0, 1.0);
        assert_eq!(layout.slider_rect(ControlSlider::Stream(7)), None);
        assert_eq!(layout.hit_at(320.0, 70.0), None);
        let volume = layout.slider_rect(ControlSlider::Volume).unwrap();
        approx(volume.w, 228.0);
    }

    #[test]
    fn brightness_row_uses_full_slider_width_with_streams() {
        let mut state = daemon();
        state.brightness_available = true;
        state.audio.streams.push(stream(1, "App", 0.5, false));
        let layout = ControlCenter::default().layout(&state, 900.0, 1.0);
        let brightness = layout.slider_rect(ControlSlider::Brightness).unwrap();
        assert_rect(brightness, 62.0, 148.0, 228.0, 36.0);
        assert_eq!(
            layout.hit_at(100.0, 160.0),
            Some(ControlHit::Slider(ControlSlider::Brightness))
        );
        assert_eq!(layout.hit_at(20.0, 160.0), None);
        approx(layout.content_height, 251.5);
        approx(layout.grid_y, 194.0);
        assert_eq!(
            layout.hit_at(100.0, 160.0),
            Some(ControlHit::Slider(ControlSlider::Brightness))
        );
    }

    #[test]
    fn network_panel_layout_hits_password_and_rows() {
        let mut state = daemon();
        state.net_wifi_present = true;
        state.net_radio = "enabled".to_string();
        state.net_sig = 60;
        state.net_networks = vec![
            wifi("Home", 60, true, false),
            wifi("Cafe", 20, false, false),
        ];
        state.net_known_ssids = vec!["Home".to_string()];
        let mut center = ControlCenter::default();
        center.net_expanded = true;
        center.password_for = "Home".to_string();
        let layout = center.layout(&state, 900.0, 1.0);
        assert!(layout.net_shown);
        approx(layout.content_height, 205.5);
        approx(layout.card_height, 272.0);
        assert_rect(layout.net_rect.unwrap(), 16.0, 16.0, 324.0, 240.0);
        assert_rect(layout.net_origin.unwrap(), 16.0, 148.0, 157.0, 73.5);
        assert_eq!(layout.net_scroll, 0.0);
        assert_eq!(layout.net_max_scroll, 0.0);
        assert_eq!(layout.net_list_content_height, 58.0);
        assert_rect(layout.net_list_rect.unwrap(), 26.0, 148.0, 304.0, 58.0);
        assert_eq!(
            layout.hit_at(8.0, 8.0),
            Some(ControlHit::NetworkBackdrop)
        );
        assert_eq!(
            layout.hit_at(100.0, 240.0),
            Some(ControlHit::NetworkPanel)
        );
        assert_eq!(
            layout.hit_at(317.0, 39.0),
            Some(ControlHit::NetworkClose)
        );
        assert_eq!(
            layout.hit_at(285.0, 39.0),
            Some(ControlHit::NetworkRefresh)
        );
        assert_eq!(
            layout.hit_at(100.0, 90.0),
            Some(ControlHit::PasswordInput)
        );
        assert_eq!(
            layout.hit_at(200.0, 128.0),
            Some(ControlHit::PasswordCancel)
        );
        assert_eq!(
            layout.hit_at(300.0, 128.0),
            Some(ControlHit::PasswordConnect)
        );
        assert_eq!(
            layout.hit_at(100.0, 160.0),
            Some(ControlHit::NetworkRow("Home".to_string()))
        );
        assert_eq!(
            layout.hit_at(313.0, 160.0),
            Some(ControlHit::NetworkForget("Home".to_string()))
        );
        assert_eq!(
            layout.hit_at(100.0, 190.0),
            Some(ControlHit::NetworkRow("Cafe".to_string()))
        );
        assert_eq!(
            layout.hit_at(313.0, 190.0),
            Some(ControlHit::NetworkRow("Cafe".to_string()))
        );

        center.password_for.clear();
        let layout = center.layout(&state, 900.0, 1.0);
        approx(layout.content_height, 205.5);
        approx(layout.card_height, 238.0);
        assert_rect(layout.net_rect.unwrap(), 16.0, 16.0, 324.0, 206.0);
        assert_rect(layout.net_list_rect.unwrap(), 26.0, 58.0, 304.0, 58.0);
        assert_eq!(
            layout.hit_at(100.0, 70.0),
            Some(ControlHit::NetworkRow("Home".to_string()))
        );
        assert_eq!(
            layout.hit_at(313.0, 70.0),
            Some(ControlHit::NetworkForget("Home".to_string()))
        );
        assert_eq!(
            layout.hit_at(100.0, 100.0),
            Some(ControlHit::NetworkRow("Cafe".to_string()))
        );
        assert_eq!(
            layout.hit_at(317.0, 39.0),
            Some(ControlHit::NetworkClose)
        );

        state.net_active_ssid = "Home".to_string();
        let layout = center.layout(&state, 900.0, 1.0);
        assert_eq!(
            layout.hit_at(283.0, 70.0),
            Some(ControlHit::NetworkDisconnect("Home".to_string()))
        );
        assert_eq!(
            layout.hit_at(313.0, 70.0),
            Some(ControlHit::NetworkForget("Home".to_string()))
        );
        assert_eq!(
            layout.hit_at(100.0, 70.0),
            Some(ControlHit::NetworkRow("Home".to_string()))
        );
    }

    #[test]
    fn network_panel_ethernet_rows_and_visibility_rules() {
        let mut state = daemon();
        state.net_eth = vec![
            eth("eth0", "connected"),
            eth("eth1", "unavailable"),
            eth("eth2", "disconnected"),
        ];
        let mut center = ControlCenter::default();
        center.net_expanded = true;
        let layout = center.layout(&state, 900.0, 1.0);
        assert!(layout.net_shown);
        assert_eq!(layout.net_list_rect, None);
        assert_eq!(layout.net_list_content_height, 0.0);
        assert_eq!(layout.net_max_scroll, 0.0);
        approx(layout.content_height, 205.5);
        approx(layout.card_height, 238.0);
        assert_rect(layout.net_rect.unwrap(), 16.0, 16.0, 324.0, 206.0);
        assert_eq!(
            layout.hit_at(8.0, 8.0),
            Some(ControlHit::NetworkBackdrop)
        );
        assert_eq!(
            layout.hit_at(317.0, 39.0),
            Some(ControlHit::NetworkClose)
        );
        assert_eq!(
            layout.hit_at(285.0, 39.0),
            Some(ControlHit::NetworkPanel)
        );
        assert_eq!(
            layout.hit_at(290.0, 115.0),
            Some(ControlHit::EthernetToggle("eth0".to_string()))
        );
        assert_eq!(
            layout.hit_at(100.0, 115.0),
            Some(ControlHit::NetworkPanel)
        );
        assert_eq!(
            layout.hit_at(100.0, 190.0),
            Some(ControlHit::NetworkPanel)
        );
        assert_eq!(
            layout
                .net_plan
                .as_ref()
                .expect("network plan")
                .eth_row_ys
                .len(),
            1
        );

        center.editing = true;
        let layout = center.layout(&state, 900.0, 1.0);
        assert!(!layout.net_shown);
        assert_eq!(layout.net_rect, None);
        center.editing = false;
        center.net_expanded = false;
        let layout = center.layout(&state, 900.0, 1.0);
        assert!(!layout.net_shown);
        center.net_expanded = true;

        let mut wifi_only = daemon();
        wifi_only.net_wifi_present = true;
        wifi_only.net_radio = "disabled".to_string();
        let layout = center.layout(&wifi_only, 900.0, 1.0);
        assert!(layout.net_shown);
        wifi_only.net_wifi_pending = "on".to_string();
        let layout = center.layout(&wifi_only, 900.0, 1.0);
        assert!(layout.net_shown);

        let mut wired = daemon();
        wired.net_eth.push(eth("eth0", "disconnected"));
        let layout = center.layout(&wired, 900.0, 1.0);
        assert!(layout.net_shown);

        center.password_for = "Home".to_string();
        let layout = center.layout(&wired, 900.0, 1.0);
        assert!(layout.net_shown);
        assert!(!layout.hits.iter().any(|(_, _, _, _, hit)| matches!(
            hit,
            ControlHit::PasswordInput
                | ControlHit::PasswordCancel
                | ControlHit::PasswordConnect
        )));

        let mut hidden_center = ControlCenter::default();
        hidden_center.net_expanded = true;
        hidden_center.sync_from_daemon(&wired);
        assert!(hidden_center.net_expanded);
        wired.net_eth[0].state = "connected".to_string();
        let mut connected_center = ControlCenter::default();
        connected_center.net_expanded = true;
        connected_center.sync_from_daemon(&wired);
        assert!(connected_center.net_expanded);
    }

    #[test]
    fn network_list_scroll_is_clamped_and_hits_are_clipped() {
        let mut state = daemon();
        state.net_wifi_present = true;
        state.net_radio = "enabled".to_string();
        state.net_networks = (0..10)
            .map(|index| wifi(&format!("Net{index}"), 50, false, false))
            .collect();
        let mut center = ControlCenter::default();
        center.net_expanded = true;
        center.net_scroll = 30.0;
        let layout = center.layout(&state, 900.0, 1.0);
        assert_eq!(layout.net_max_scroll, 148.0);
        assert_eq!(layout.net_scroll, 30.0);
        assert_eq!(layout.net_list_content_height, 298.0);
        approx(layout.card_height, 274.0);
        assert_rect(layout.net_rect.unwrap(), 16.0, 16.0, 324.0, 242.0);
        assert_rect(layout.net_list_rect.unwrap(), 26.0, 58.0, 304.0, 150.0);
        assert_eq!(
            layout.hit_at(100.0, 50.0),
            Some(ControlHit::NetworkPanel)
        );
        assert_eq!(
            layout.hit_at(100.0, 70.0),
            Some(ControlHit::NetworkRow("Net1".to_string()))
        );
        assert_eq!(
            layout.hit_at(100.0, 190.0),
            Some(ControlHit::NetworkRow("Net5".to_string()))
        );
        assert_eq!(
            layout.hit_at(100.0, 210.0),
            Some(ControlHit::NetworkPanel)
        );

        center.net_scroll = 1000.0;
        let layout = center.layout(&state, 900.0, 1.0);
        assert_eq!(layout.net_scroll, 148.0);
        assert_eq!(
            layout.hit_at(100.0, 194.0),
            Some(ControlHit::NetworkRow("Net9".to_string()))
        );
        assert_eq!(
            layout.hit_at(100.0, 74.0),
            Some(ControlHit::NetworkRow("Net5".to_string()))
        );
        assert_eq!(
            layout.hit_at(100.0, 59.0),
            Some(ControlHit::NetworkPanel)
        );
        assert_eq!(layout.hit_at(100.0, 300.0), None);
        center.net_scroll = -10.0;
        let layout = center.layout(&state, 900.0, 1.0);
        assert_eq!(layout.net_scroll, 0.0);
        assert_eq!(
            layout.hit_at(100.0, 70.0),
            Some(ControlHit::NetworkRow("Net0".to_string()))
        );
    }

    #[test]
    fn outer_scroll_clips_and_shifts_hits() {
        let mut center = ControlCenter::default();
        center.tiles = TileId::ALL
            .iter()
            .enumerate()
            .map(|(index, id)| Tile {
                id: *id,
                span: 1,
                slot: index as i64,
            })
            .collect();
        center.editing = true;
        center.scroll = 1000.0;
        let layout = center.layout(&daemon(), 400.0, 1.0);
        approx(layout.max_scroll, 168.0);
        approx(layout.scroll, 168.0);
        approx(layout.content_height, 456.0);
        assert_eq!(layout.empty_slots, vec![10, 11, 12, 13, 14, 15]);
        assert!(!layout.hits.iter().any(|(_, _, _, _, hit)| {
            matches!(hit, ControlHit::Header(_))
        }));
        for (_, y, _, h, _) in &layout.hits {
            assert!(*y >= layout.margin - 0.01);
            assert!(*y + *h <= layout.margin + layout.viewport_height + 0.01);
        }
        let bottom = Tile {
            id: TileId::StayAwake,
            span: 1,
            slot: 9,
        };
        assert_rect(
            layout.tile_rect(&bottom).unwrap(),
            99.5,
            147.0,
            73.5,
            73.5,
        );
        assert_eq!(
            layout.hit_at(130.0, 180.0),
            Some(ControlHit::TileDrag(TileId::StayAwake))
        );
        center.scroll = -50.0;
        let layout = center.layout(&daemon(), 400.0, 1.0);
        approx(layout.scroll, 0.0);
        assert_eq!(
            layout.hit_at(20.0, 20.0),
            Some(ControlHit::Header(HeaderButton::Settings))
        );
    }

    #[test]
    fn drag_layout_adds_target_row_and_offsets_dragged_tile() {
        let mut state = daemon();
        state.bluetooth.available = true;
        let mut center = ControlCenter::default();
        center.editing = true;
        center.begin_tile_drag(TileId::Bluetooth, 100.0, 150.0);
        let step = 73.5 + 10.0;
        center.update_tile_drag(100.0, 150.0 + 4.0 * step, 73.5, 10.0);
        assert_eq!(center.drag_target_slot, 18);
        let layout = center.layout(&state, 900.0, 1.0);
        assert_eq!(layout.grid_height, 5.0 * 73.5 + 4.0 * 10.0);
        assert_rect(
            layout.drag_target_rect.unwrap(),
            16.0 + 2.0 * step,
            148.0 + 4.0 * step,
            73.5,
            73.5,
        );
        assert_eq!(
            layout.hit_at(183.0 + 20.0, 148.0 + 4.0 * step + 20.0),
            Some(ControlHit::TileDrag(TileId::Bluetooth))
        );
        assert_eq!(center.drag_offset(), (0.0, 4.0 * step));

        center.cancel_tile_drag();
        center.drag_target_slot = -1;
        let layout = center.layout(&state, 900.0, 1.0);
        assert_eq!(layout.drag_target_rect, None);
        assert_eq!(layout.grid_height, 2.0 * 73.5 + 10.0);
    }

    #[test]
    fn layout_params_reflect_control_center_state() {
        let mut center = ControlCenter::default();
        center.editing = true;
        center.volume_expanded = true;
        center.net_expanded = true;
        center.password_for = "Home".to_string();
        center.scroll = 12.0;
        center.net_scroll = 24.0;
        center.begin_tile_drag(TileId::Wifi, 5.0, 6.0);
        center.update_tile_drag(25.0, 36.0, 73.5, 10.0);
        let params = center.layout_params(800.0, 2.0);
        approx(params.screen_height, 800.0);
        approx(params.dpr, 2.0);
        approx(params.scroll, 12.0);
        assert!(params.editing);
        assert!(params.volume_expanded);
        assert!(params.net_expanded);
        assert_eq!(params.password_for, "Home");
        assert_eq!(params.drag_tile, Some(TileId::Wifi));
        assert_eq!(params.drag_target_slot, 0);
        approx(params.drag_dx, 20.0);
        approx(params.drag_dy, 30.0);
        approx(params.net_scroll, 24.0);
    }

    #[test]
    fn color_and_scalar_animations_finish_at_duration_boundaries() {
        let mut center = ControlCenter::default();
        let now = Instant::now();
        let duration = Duration::from_millis(200);
        let start = Color::rgba(10, 20, 30, 255);
        let end = Color::rgba(110, 220, 255, 255);
        assert_eq!(
            center.color_anim("accent", start, now, duration, Ease::OutCubic),
            start
        );
        assert!(!center.animating(now));
        assert_eq!(
            center.color_anim("accent", end, now, duration, Ease::OutCubic),
            start
        );
        assert!(center.animating(now));
        assert!(center.color_anims["accent"].active(now));
        let mid = center.color_anim(
            "accent",
            end,
            now + Duration::from_millis(100),
            duration,
            Ease::OutCubic,
        );
        assert!(mid.r > start.r && mid.r < end.r);
        assert!(mid.g > start.g && mid.g < end.g);
        assert!(mid.b > start.b && mid.b < end.b);
        assert_eq!(
            center.color_anim("accent", end, now + duration, duration, Ease::OutCubic),
            end
        );
        assert!(!center.color_anims["accent"].active(now + duration));
        assert!(!center.animating(now + duration));

        assert!(center
            .scalar_anim("alpha", 0.0, now, duration, Ease::OutCubic)
            .abs()
            < 0.0001);
        assert!(center
            .scalar_anim("alpha", 1.0, now, duration, Ease::OutCubic)
            .abs()
            < 0.0001);
        assert!(center.animating(now));
        assert!(center.scalar_anims["alpha"].active(now));
        let mid = center.scalar_anim(
            "alpha",
            1.0,
            now + Duration::from_millis(100),
            duration,
            Ease::OutCubic,
        );
        assert!(mid > 0.5 && mid < 1.0);
        approx(
            center.scalar_anim("alpha", 1.0, now + duration, duration, Ease::OutCubic),
            1.0,
        );
        assert!(!center.scalar_anims["alpha"].active(now + duration));
        assert!(!center.animating(now + duration));
    }

    #[test]
    fn prepare_layout_animates_panels_grid_and_clamps_scroll() {
        let mut state = daemon();
        state.audio.streams = vec![stream(1, "Firefox", 0.5, false)];
        state.net_wifi_present = true;
        state.net_radio = "enabled".to_string();
        state.net_networks = vec![wifi("Home", 80, true, true)];
        let mut center = ControlCenter::default();
        center.volume_expanded = true;
        center.net_expanded = true;
        let expected = center.layout(&state, 400.0, 1.0);
        assert!(expected.app_shown);
        assert!(expected.net_shown);
        assert!(!expected.unused_shown);
        let now = Instant::now();
        center.scroll = 5000.0;
        center.net_scroll = 5000.0;
        let start = center.prepare_layout(&state, 400.0, 1.0, now);
        assert!(start.app_shown);
        assert!(start.net_shown);
        approx(start.app_height, 0.0);
        approx(start.net_height, 0.0);
        approx(start.grid_height, expected.grid_height);
        assert!(start.scroll <= start.max_scroll + 0.01);
        assert!(start.scroll < expected.max_scroll - 0.01);
        approx(center.scroll, start.scroll);
        assert!(center.animating(now));

        let half = now + DURATION_PANEL_HEIGHT / 2;
        center.scroll = 5000.0;
        let mid = center.prepare_layout(&state, 400.0, 1.0, half);
        assert!(mid.app_height > 0.0 && mid.app_height < expected.app_height);
        assert!(mid.net_height > 0.0 && mid.net_height < expected.net_height);
        let opacity = center.panel_opacity("app", half);
        assert!(opacity > 0.0 && opacity < 1.0);
        assert!(center.animating(half));

        let app_end = now + DURATION_PANEL_HEIGHT;
        center.scroll = 5000.0;
        let app_done = center.prepare_layout(&state, 400.0, 1.0, app_end);
        approx(app_done.app_height, expected.app_height);
        approx(center.panel_opacity("app", app_end), 1.0);
        assert!(app_done.net_height > 0.0);
        assert!(app_done.net_height < expected.net_height);
        assert!(center.animating(app_end));

        let end = now + DURATION_NET_PANEL;
        center.scroll = 5000.0;
        let full = center.prepare_layout(&state, 400.0, 1.0, end);
        approx(full.app_height, expected.app_height);
        approx(full.net_height, expected.net_height);
        approx(center.panel_opacity("net", end), 1.0);
        assert!(!center.animating(end));

        let edit = end + Duration::from_millis(50);
        center.editing = true;
        center.scroll = 5000.0;
        let edit_start = center.prepare_layout(&state, 400.0, 1.0, edit);
        assert!(!edit_start.net_shown);
        assert!(edit_start.unused_shown);
        approx(edit_start.app_height, expected.app_height);
        approx(edit_start.net_height, expected.net_height);
        approx(edit_start.unused_height, 0.0);
        approx(edit_start.grid_height, expected.grid_height);
        assert!(edit_start.scroll <= edit_start.max_scroll + 0.01);
        assert!(center.animating(edit));

        let edit_half = edit + DURATION_NET_PANEL / 2;
        center.scroll = 5000.0;
        let edit_mid = center.prepare_layout(&state, 400.0, 1.0, edit_half);
        assert!(edit_mid.grid_height > expected.grid_height);
        assert!(edit_mid.unused_height > 0.0);
        assert!(edit_mid.app_height > 0.0 && edit_mid.app_height < expected.app_height + 0.01);
        assert!(edit_mid.net_height > 0.0);

        let edit_end = edit + DURATION_NET_PANEL;
        center.scroll = 5000.0;
        let edit_full = center.prepare_layout(&state, 400.0, 1.0, edit_end);
        let mut baseline_edit = ControlCenter::default();
        baseline_edit.editing = true;
        let expected_edit = baseline_edit.layout(&state, 400.0, 1.0);
        approx(edit_full.grid_height, expected_edit.grid_height);
        approx(edit_full.unused_height, expected_edit.unused_height);
        approx(edit_full.app_height, 0.0);
        approx(edit_full.net_height, 0.0);
        approx(center.panel_opacity("app", edit_end), 0.0);
        approx(center.panel_opacity("net", edit_end), 0.0);
        assert!(!center.animating(edit_end));
    }

    #[test]
    fn network_panel_open_and_close_stay_synchronized() {
        let mut state = daemon();
        state.net_wifi_present = true;
        state.net_radio = "enabled".to_string();
        state.net_networks = vec![
            wifi("Home", 60, true, true),
            wifi("Cafe", 20, false, false),
        ];
        let mut center = ControlCenter::default();
        center.net_expanded = true;
        center.password_for = "Cafe".to_string();
        let expected = center.layout(&state, 900.0, 1.0);
        let full_h = expected.net_height;
        let base = ControlCenter::default().layout(&state, 900.0, 1.0);
        assert!(expected.card_height > base.card_height);
        let now = Instant::now();
        let start = center.prepare_layout(&state, 900.0, 1.0, now);
        approx(start.net_height, 0.0);
        approx(center.panel_opacity("net", now), 0.0);
        approx(start.card_height, base.card_height);
        let mid_at = now + DURATION_NET_PANEL / 2;
        let mid = center.prepare_layout(&state, 900.0, 1.0, mid_at);
        assert!(mid.net_height > 0.0 && mid.net_height < full_h);
        approx(center.panel_opacity("net", mid_at), mid.net_height / full_h);
        assert!(mid.card_height >= base.card_height && mid.card_height <= expected.card_height);
        assert!(center.animating(mid_at));
        let late_at = now + DURATION_NET_PANEL * 9 / 10;
        let late = center.prepare_layout(&state, 900.0, 1.0, late_at);
        assert!(late.net_height > full_h * 0.8 && late.net_height < full_h);
        assert!(late.card_height > base.card_height && late.card_height < expected.card_height);
        let open_at = now + DURATION_NET_PANEL;
        let open = center.prepare_layout(&state, 900.0, 1.0, open_at);
        approx(open.net_height, full_h);
        approx(open.card_height, expected.card_height);
        approx(center.panel_opacity("net", open_at), 1.0);
        assert!(!center.animating(open_at));
        let close_at = open_at + Duration::from_millis(20);
        center.net_expanded = false;
        let close_start = center.prepare_layout(&state, 900.0, 1.0, close_at);
        approx(close_start.net_height, full_h);
        let close_mid_at = close_at + DURATION_NET_PANEL / 2;
        let close_mid = center.prepare_layout(&state, 900.0, 1.0, close_mid_at);
        assert!(close_mid.net_rect.is_some());
        assert!(close_mid.net_height > 0.0 && close_mid.net_height < full_h);
        approx(
            center.panel_opacity("net", close_mid_at),
            close_mid.net_height / full_h,
        );
        assert!(close_mid.card_height >= base.card_height);
        assert!(close_mid.card_height < expected.card_height);
        assert!(center.animating(close_mid_at));
        let close_end_at = close_at + DURATION_NET_PANEL;
        let closed = center.prepare_layout(&state, 900.0, 1.0, close_end_at);
        assert_eq!(closed.net_rect, None);
        approx(closed.net_height, 0.0);
        approx(closed.card_height, base.card_height);
        approx(center.panel_opacity("net", close_end_at), 0.0);
        assert!(!center.animating(close_end_at));
    }

    #[test]
    fn slider_values_hold_release_and_wave_lifecycle() {
        let mut center = ControlCenter::default();
        let now = Instant::now();
        center.begin_slider_drag(ControlSlider::Volume, 0.4, now);
        let key = slider_key(ControlSlider::Volume);
        let (amount_start, _) = center.slider_wave(&key, now);
        approx(amount_start, 0.0);
        let (amount_mid, phase_mid) =
            center.slider_wave(&key, now + Duration::from_millis(90));
        assert!(amount_mid > 0.0 && amount_mid < 1.0);
        assert!(phase_mid > 0.0 && phase_mid < 1.0);
        let (amount_in, _) = center.slider_wave(&key, now + DURATION_SLIDER_WAVE_IN);
        approx(amount_in, 1.0);

        let (shown, visual) = center.slider_values(
            ControlSlider::Volume,
            0.2,
            now + Duration::from_millis(50),
            true,
        );
        approx(shown, 0.4);
        approx(visual, 0.4);

        let release = now + Duration::from_millis(100);
        center.end_slider_drag(ControlSlider::Volume, 0.2, release);
        let (shown, _) = center.slider_values(
            ControlSlider::Volume,
            0.2,
            now + Duration::from_millis(200),
            false,
        );
        approx(shown, 0.4);
        assert!(center.animating(now + Duration::from_millis(200)));
        let (shown, _) = center.slider_values(
            ControlSlider::Volume,
            0.405,
            now + Duration::from_millis(250),
            false,
        );
        approx(shown, 0.405);
        let (amount_end, _) =
            center.slider_wave(&key, release + DURATION_SLIDER_WAVE_HOLD + DURATION_SLIDER_WAVE_OUT);
        approx(amount_end, 0.0);
        assert!(!center.slider_waves.contains_key(&key));

        center.begin_slider_drag(ControlSlider::Mic, 0.9, now);
        center.end_slider_drag(ControlSlider::Mic, 0.5, now);
        let (shown, _) = center.slider_values(
            ControlSlider::Mic,
            0.5,
            now + Duration::from_millis(2499),
            false,
        );
        approx(shown, 0.9);
        let (shown, _) = center.slider_values(
            ControlSlider::Mic,
            0.5,
            now + Duration::from_millis(2500),
            false,
        );
        approx(shown, 0.5);

        let pulse_at = now + Duration::from_secs(5);
        center.slider_values(ControlSlider::Volume, 0.6, pulse_at, true);
        assert!(center.slider_waves.contains_key(&key));
        let (pulse_amount, _) = center.slider_wave(&key, pulse_at + DURATION_SLIDER_WAVE_IN);
        approx(pulse_amount, 1.0);
        let (pulse_end, _) = center.slider_wave(
            &key,
            pulse_at + DURATION_SLIDER_WAVE_HOLD + DURATION_SLIDER_WAVE_OUT,
        );
        approx(pulse_end, 0.0);
        assert!(!center.slider_waves.contains_key(&key));
    }

    #[test]
    fn switching_slider_drag_releases_previous_wave_and_ignores_orphans() {
        let mut center = ControlCenter::default();
        let now = Instant::now();
        center.begin_slider_drag(ControlSlider::Volume, 0.4, now);
        assert!(center.animating(now));
        center.begin_slider_drag(ControlSlider::Mic, 0.3, now);
        let volume_key = slider_key(ControlSlider::Volume);
        let mic_key = slider_key(ControlSlider::Mic);
        assert!(center.slider_waves.get(&volume_key).unwrap().released.is_some());
        assert!(center.slider_waves.get(&mic_key).unwrap().released.is_none());
        center.slider_waves.insert(
            "slider:orphan".to_string(),
            SliderWaveAnim {
                started: now,
                released: None,
            },
        );
        assert!(center.animating(now));
        center.cancel_slider_drag(now);
        assert!(!center.animating(now + Duration::from_secs(10)));
    }

    #[test]
    fn hit_and_slider_keys_are_stable_and_distinct() {
        assert_eq!(
            hit_key(&ControlHit::Header(HeaderButton::Settings)),
            "header:Settings"
        );
        assert_eq!(hit_key(&ControlHit::Header(HeaderButton::Edit)), "header:Edit");
        assert_eq!(
            hit_key(&ControlHit::Header(HeaderButton::Power)),
            "header:Power"
        );
        assert_eq!(hit_key(&ControlHit::VolumeMute), "volume:mute");
        assert_eq!(hit_key(&ControlHit::VolumeExpand), "volume:expand");
        assert_eq!(hit_key(&ControlHit::MicMute), "mic:mute");
        assert_eq!(hit_key(&ControlHit::NetworkClose), "network:close");
        assert_eq!(hit_key(&ControlHit::NetworkRefresh), "network:refresh");
        assert_eq!(
            hit_key(&ControlHit::NetworkDisconnect("A".to_string())),
            "network:disconnect:A"
        );
        assert_eq!(hit_key(&ControlHit::PasswordInput), "password:input");
        assert_eq!(hit_key(&ControlHit::PasswordCancel), "password:cancel");
        assert_eq!(hit_key(&ControlHit::PasswordConnect), "password:connect");
        let sliders = [
            (ControlSlider::Volume, "slider:volume"),
            (ControlSlider::Mic, "slider:mic"),
            (ControlSlider::Brightness, "slider:brightness"),
            (ControlSlider::Stream(42), "slider:stream:42"),
        ];
        for (id, expected) in sliders {
            assert_eq!(slider_key(id), expected);
            assert_eq!(hit_key(&ControlHit::Slider(id)), expected);
        }
        assert_ne!(
            slider_key(ControlSlider::Stream(1)),
            slider_key(ControlSlider::Stream(2))
        );
        assert_ne!(
            hit_key(&ControlHit::TileCircle(TileId::Wifi)),
            hit_key(&ControlHit::TileBody(TileId::Wifi))
        );
        assert_ne!(
            hit_key(&ControlHit::NetworkRow("A".to_string())),
            hit_key(&ControlHit::NetworkRow("B".to_string()))
        );
    }

    #[test]
    fn reset_for_open_clears_all_transient_state() {
        let mut center = ControlCenter::default();
        center.active = true;
        let old = Instant::now() - Duration::from_secs(5);
        center.editing = true;
        center.volume_expanded = true;
        center.net_expanded = true;
        center.password_for = "Home".to_string();
        center.password_input = "secret".to_string();
        center.scroll = 50.0;
        center.net_scroll = 60.0;
        center.hover = Some(ControlHit::VolumeMute);
        center.pressed = Some(ControlHit::MicMute);
        center.press_pos = Some((1.0, 2.0));
        center.connecting_ssid = "Home".to_string();
        center.connecting_step = 3;
        center.connecting_since = old;
        center.begin_slider_drag(ControlSlider::Volume, 0.6, old);
        center.update_slider_drag(0.7);
        center.end_slider_drag(ControlSlider::Volume, 0.2, old);
        center.begin_slider_drag(ControlSlider::Mic, 0.3, old);
        center.slider_values(ControlSlider::Volume, 0.2, old, true);
        center.slider_values(ControlSlider::Mic, 0.3, old, false);
        center.start_ripple("header:Settings", 5.0, 6.0, old);
        center.scalar_anim("alpha", 1.0, old, Duration::from_millis(100), Ease::OutCubic);
        center.color_anim(
            "accent",
            Color::rgba(1, 2, 3, 255),
            old,
            Duration::from_millis(100),
            Ease::OutCubic,
        );
        center.panel_anims.insert(
            "app".to_string(),
            PanelAnim {
                height: ScalarAnim::new(0.0, 10.0, old, Duration::from_millis(100), Ease::OutCubic),
                opacity: ScalarAnim::new(0.0, 1.0, old, Duration::from_millis(100), Ease::OutCubic),
            },
        );
        center.grid_anim = Some(ScalarAnim::new(
            0.0,
            10.0,
            old,
            Duration::from_millis(100),
            Ease::OutCubic,
        ));
        let snapshot = TileSnapshot {
            tile: Tile::new(TileId::Wifi, 2, 0),
            rect: Rect::new(0.0, 0.0, 10.0, 10.0),
            label: "Wi-Fi".to_string(),
            icon: "wifi",
            checked: true,
            interactive: true,
            move_anim: None,
        };
        center.seen_tiles.insert(TileId::Wifi);
        center.tile_enter.insert(TileId::Wifi, old);
        center.tile_snapshots.insert(TileId::Wifi, snapshot.clone());
        center.exiting_tiles.push(ExitingTile {
            snapshot,
            start: old,
        });
        center.begin_tile_drag(TileId::Wifi, 3.0, 4.0);

        center.reset_for_open();

        assert!(center.active);
        assert!(!center.editing);
        assert!(!center.volume_expanded);
        assert!(!center.net_expanded);
        assert!(center.password_for.is_empty());
        assert!(center.password_input.is_empty());
        approx(center.scroll, 0.0);
        approx(center.net_scroll, 0.0);
        assert!(center.hover.is_none());
        assert!(center.pressed.is_none());
        assert!(center.press_pos.is_none());
        assert!(center.connecting_ssid.is_empty());
        assert_eq!(center.connecting_step, 0);
        assert!(center.connecting_since > old + Duration::from_secs(4));
        assert!(center.slider_dragging.is_none());
        approx(center.slider_drag_value, 0.0);
        assert!(center.slider_held.is_empty());
        assert!(center.slider_anims.is_empty());
        assert!(center.slider_waves.is_empty());
        assert!(center.slider_shown.is_empty());
        assert!(center.ripples.is_empty());
        assert!(center.color_anims.is_empty());
        assert!(center.scalar_anims.is_empty());
        assert!(center.panel_anims.is_empty());
        assert!(center.grid_anim.is_none());
        assert!(center.seen_tiles.is_empty());
        assert!(center.tile_enter.is_empty());
        assert!(center.tile_snapshots.is_empty());
        assert!(center.exiting_tiles.is_empty());
        assert!(center.drag_tile.is_none());
        assert_eq!(center.drag_target_slot, -1);
        assert_eq!(center.drag_start, (0.0, 0.0));
        assert_eq!(center.drag_pointer, (0.0, 0.0));
        assert_eq!(center.tiles, default_tiles());
    }

    #[test]
    fn connecting_step_cycles_every_250ms_and_resets() {
        let mut center = ControlCenter::default();
        let now = Instant::now();
        assert_eq!(center.update_connecting("Home", now), 0);
        assert_eq!(center.update_connecting("Home", now + Duration::from_millis(249)), 0);
        assert_eq!(center.update_connecting("Home", now + Duration::from_millis(250)), 1);
        assert_eq!(center.update_connecting("Home", now + Duration::from_millis(999)), 3);
        assert_eq!(center.update_connecting("Home", now + Duration::from_millis(1000)), 4);
        assert_eq!(center.update_connecting("Home", now + Duration::from_millis(1250)), 0);
        assert_eq!(center.update_connecting("", now + Duration::from_millis(1300)), 0);
        assert_eq!(center.connecting_step, 0);
        assert!(center.connecting_ssid.is_empty());
        assert_eq!(center.update_connecting("Home", now + Duration::from_secs(5)), 0);
        let mut state = daemon();
        state.net_connecting = "Home".to_string();
        assert!(center.connecting_animating(&state));
        state.net_connecting.clear();
        assert!(!center.connecting_animating(&state));
    }

    #[test]
    fn connecting_redraw_needed_tracks_boundaries_and_clears() {
        let mut center = ControlCenter::default();
        let mut state = daemon();
        let now = Instant::now();
        state.net_connecting = "Home".to_string();
        assert!(center.connecting_redraw_needed(&state, now));
        center.update_connecting("Home", now);
        assert!(!center.connecting_redraw_needed(&state, now));
        assert!(!center.connecting_redraw_needed(&state, now + Duration::from_millis(249)));
        assert_eq!(
            center.connecting_next_step_delay(now),
            Some(Duration::from_millis(250))
        );
        assert_eq!(
            center.connecting_next_step_delay(now + Duration::from_millis(100)),
            Some(Duration::from_millis(150))
        );
        assert!(center.connecting_redraw_needed(&state, now + Duration::from_millis(250)));
        center.update_connecting("Home", now + Duration::from_millis(250));
        assert!(!center.connecting_redraw_needed(&state, now + Duration::from_millis(250)));
        assert_eq!(
            center.connecting_next_step_delay(now + Duration::from_millis(250)),
            Some(Duration::from_millis(250))
        );
        state.net_connecting = "Office".to_string();
        assert!(center.connecting_redraw_needed(&state, now + Duration::from_millis(260)));
        state.net_connecting.clear();
        assert!(center.connecting_redraw_needed(&state, now + Duration::from_millis(260)));
        center.update_connecting("", now + Duration::from_millis(260));
        assert!(!center.connecting_redraw_needed(&state, now + Duration::from_millis(260)));
        assert_eq!(center.connecting_next_step_delay(now + Duration::from_millis(260)), None);
    }

    #[test]
    fn wheel_slider_target_steps_in_five_percent_increments() {
        approx(wheel_slider_target(0.5, 1.0), 0.55);
        approx(wheel_slider_target(0.5, -1.0), 0.45);
        approx(wheel_slider_target(0.5, 2.0), 0.6);
        approx(wheel_slider_target(0.0, -1.0), 0.0);
        approx(wheel_slider_target(1.0, 1.0), 1.0);
        approx(wheel_slider_target(0.98, 1.0), 1.0);
    }

    #[test]
    fn slider_target_reports_clamped_daemon_values() {
        let mut state = daemon();
        approx(slider_target(&state, ControlSlider::Volume), 0.0);
        approx(slider_target(&state, ControlSlider::Mic), 0.0);
        state.audio.vol = 50;
        approx(slider_target(&state, ControlSlider::Volume), 0.5);
        state.audio.vol = 150;
        approx(slider_target(&state, ControlSlider::Volume), 1.0);
        state.audio.mic_vol = 25;
        approx(slider_target(&state, ControlSlider::Mic), 0.25);
        state.brightness = 0.5;
        approx(slider_target(&state, ControlSlider::Brightness), 0.5);
        state.brightness = 1.4;
        approx(slider_target(&state, ControlSlider::Brightness), 1.0);
        state.brightness = -0.3;
        approx(slider_target(&state, ControlSlider::Brightness), 0.0);
        state.brightness = f32::NAN;
        approx(slider_target(&state, ControlSlider::Brightness), 0.0);
        state.audio.streams = vec![
            stream(7, "App", 0.42, false),
            stream(8, "Broken", f64::NAN, false),
            stream(9, "Loud", 2.0, false),
        ];
        approx(slider_target(&state, ControlSlider::Stream(7)), 0.42);
        approx(slider_target(&state, ControlSlider::Stream(8)), 0.0);
        approx(slider_target(&state, ControlSlider::Stream(9)), 1.0);
        approx(slider_target(&state, ControlSlider::Stream(99)), 0.0);
    }

    #[test]
    fn slider_message_with_seq_adds_sequences_to_audio_only() {
        assert_eq!(
            slider_message_with_seq(ControlSlider::Volume, 0.5, 42),
            json!({"op": "audio.setVol", "value": 50, "seq": 42})
        );
        assert_eq!(
            slider_message_with_seq(ControlSlider::Mic, 0.25, 43),
            json!({"op": "audio.setMicVol", "value": 25, "seq": 43})
        );
        assert_eq!(
            slider_message_with_seq(ControlSlider::Stream(7), 0.75, 44),
            json!({"op": "audio.setStreamVol", "id": 7, "value": 75, "seq": 44})
        );
        assert_eq!(
            slider_message_with_seq(ControlSlider::Brightness, 0.5, 45),
            json!({"op": "brightness.set", "value": 0.5})
        );
        assert_eq!(
            slider_message(ControlSlider::Volume, 0.5),
            json!({"op": "audio.setVol", "value": 50})
        );
        assert_eq!(
            slider_message_with_seq(ControlSlider::Volume, f32::NAN, 46),
            json!({"op": "audio.setVol", "value": 0, "seq": 46})
        );
    }

    #[test]
    fn activate_hit_maps_headers_and_audio_controls() {
        let state = daemon();
        let mut center = ControlCenter::default();

        let settings = center.activate_hit(
            &ControlHit::Header(HeaderButton::Settings),
            &state,
            Some("DP-1"),
        );
        assert_eq!(
            only_message(&settings),
            &json!({"op": "ui.settings.openTab", "tab": 0, "screen": "DP-1"})
        );

        let power = center.activate_hit(&ControlHit::Header(HeaderButton::Power), &state, None);
        assert!(power.spawn_power);
        assert_eq!(only_message(&power), &json!({"op": "ui.control.close"}));

        center.net_expanded = true;
        center.begin_tile_drag(TileId::Bluetooth, 1.0, 2.0);
        let edit = center.activate_hit(&ControlHit::Header(HeaderButton::Edit), &state, None);
        assert_eq!(edit, ActionOutcome::default());
        assert!(center.editing);
        assert!(!center.net_expanded);
        center.activate_hit(&ControlHit::Header(HeaderButton::Edit), &state, None);
        assert!(!center.editing);
        assert_eq!(center.drag_tile, None);

        assert_eq!(
            only_message(&center.activate_hit(&ControlHit::VolumeMute, &state, None)),
            &json!({"op": "audio.toggleMute"})
        );
        assert_eq!(
            only_message(&center.activate_hit(&ControlHit::MicMute, &state, None)),
            &json!({"op": "audio.toggleMicMute"})
        );
        assert_eq!(
            only_message(&center.activate_hit(&ControlHit::StreamMute(7), &state, None)),
            &json!({"op": "audio.toggleStreamMute", "id": 7})
        );
        assert_eq!(
            center.activate_hit(&ControlHit::VolumeExpand, &state, None),
            ActionOutcome::default()
        );
        assert!(center.volume_expanded);
        center.activate_hit(&ControlHit::VolumeExpand, &state, None);
        assert!(!center.volume_expanded);

        assert_eq!(
            center.activate_hit(&ControlHit::Slider(ControlSlider::Volume), &state, None),
            ActionOutcome::default()
        );
        assert_eq!(
            center.activate_hit(&ControlHit::TileDrag(TileId::Bluetooth), &state, None),
            ActionOutcome::default()
        );
        assert_eq!(
            center.activate_hit(&ControlHit::PasswordInput, &state, None),
            ActionOutcome::default()
        );
    }

    #[test]
    fn activate_hit_handles_tiles_edit_and_persistence() {
        let mut state = daemon();
        state.bluetooth.available = true;
        state.bluetooth.enabled = false;
        state.net_wifi_present = true;
        state.net_radio = "enabled".to_string();
        let mut center = ControlCenter::default();
        let original = center.tiles.clone();

        assert_eq!(
            only_message(&center.activate_hit(
                &ControlHit::TileBody(TileId::Bluetooth),
                &state,
                None
            )),
            &json!({"op": "bluetooth.setEnabled", "enabled": true})
        );
        assert_eq!(
            only_message(&center.activate_hit(
                &ControlHit::TileCircle(TileId::Bluetooth),
                &state,
                None
            )),
            &json!({"op": "bluetooth.setEnabled", "enabled": true})
        );
        state.bluetooth.available = false;
        assert_eq!(
            center.activate_hit(&ControlHit::TileBody(TileId::Bluetooth), &state, None),
            ActionOutcome::default()
        );
        state.bluetooth.available = true;

        center.net_expanded = true;
        assert_eq!(
            only_message(&center.activate_hit(
                &ControlHit::TileCircle(TileId::Wifi),
                &state,
                None
            )),
            &json!({"op": "net.toggleWifi", "on": false})
        );
        assert!(!center.net_expanded);
        assert_eq!(
            center.activate_hit(&ControlHit::TileBody(TileId::Wifi), &state, None),
            ActionOutcome::default()
        );
        assert!(center.net_expanded);

        center.editing = true;
        center.net_expanded = true;
        assert_eq!(
            center.activate_hit(&ControlHit::TileBody(TileId::Bluetooth), &state, None),
            ActionOutcome::default()
        );
        assert_eq!(
            center.activate_hit(&ControlHit::TileCircle(TileId::Wifi), &state, None),
            ActionOutcome::default()
        );
        assert!(center.net_expanded);
        center.editing = false;

        let added = center.activate_hit(&ControlHit::UnusedTile(TileId::Dnd), &state, None);
        assert_eq!(only_message(&added), &tiles_persist_message(&center.tiles));
        assert!(center.tiles.iter().any(|tile| tile.id == TileId::Dnd));
        assert_eq!(center.tiles.len(), original.len() + 1);
        assert_eq!(
            center.activate_hit(&ControlHit::UnusedTile(TileId::Dnd), &state, None),
            ActionOutcome::default()
        );

        let resized = center.activate_hit(&ControlHit::TileResize(TileId::Wifi), &state, None);
        assert_eq!(only_message(&resized), &tiles_persist_message(&center.tiles));
        assert_eq!(center.tile_span(TileId::Wifi), 1);
        let resized_back =
            center.activate_hit(&ControlHit::TileResize(TileId::Wifi), &state, None);
        assert_eq!(
            only_message(&resized_back),
            &tiles_persist_message(&center.tiles)
        );
        assert_eq!(center.tile_span(TileId::Wifi), 2);
        assert_eq!(
            center.activate_hit(&ControlHit::TileResize(TileId::Performance), &state, None),
            ActionOutcome::default()
        );

        let removed = center.activate_hit(&ControlHit::TileRemove(TileId::Dnd), &state, None);
        assert_eq!(only_message(&removed), &tiles_persist_message(&center.tiles));
        assert!(!center.tiles.iter().any(|tile| tile.id == TileId::Dnd));
        assert_eq!(
            center.activate_hit(&ControlHit::TileRemove(TileId::Dnd), &state, None),
            ActionOutcome::default()
        );
    }

    #[test]
    fn activate_hit_handles_network_and_password_actions() {
        let mut state = daemon();
        state.net_wifi_present = true;
        state.net_radio = "enabled".to_string();
        state.net_eth.push(eth("eth0", "connected"));
        state.net_eth.push(eth("eth1", "unavailable"));
        state.net_networks = vec![
            wifi("Active", 80, true, true),
            wifi("Open", 50, false, false),
            wifi("Home", 60, true, false),
        ];
        state.net_known_ssids = vec!["Active".to_string()];
        let mut center = ControlCenter::default();

        center.net_expanded = true;
        assert_eq!(
            center.activate_hit(&ControlHit::NetworkClose, &state, None),
            ActionOutcome::default()
        );
        assert!(!center.net_expanded);

        assert_eq!(
            only_message(&center.activate_hit(&ControlHit::NetworkRefresh, &state, None)),
            &json!({"op": "net.scan"})
        );
        state.net_radio = "disabled".to_string();
        assert_eq!(
            center.activate_hit(&ControlHit::NetworkRefresh, &state, None),
            ActionOutcome::default()
        );
        state.net_radio = "enabled".to_string();

        assert_eq!(
            only_message(&center.activate_hit(
                &ControlHit::EthernetToggle("eth0".to_string()),
                &state,
                None
            )),
            &json!({"op": "net.setEthernet", "device": "eth0", "on": false})
        );
        assert_eq!(
            center.activate_hit(
                &ControlHit::EthernetToggle("eth1".to_string()),
                &state,
                None
            ),
            ActionOutcome::default()
        );
        assert_eq!(
            center.activate_hit(
                &ControlHit::EthernetToggle("eth9".to_string()),
                &state,
                None
            ),
            ActionOutcome::default()
        );

        assert_eq!(
            center.activate_hit(&ControlHit::NetworkRow("Active".to_string()), &state, None),
            ActionOutcome::default()
        );
        assert_eq!(
            only_message(&center.activate_hit(
                &ControlHit::NetworkDisconnect("Active".to_string()),
                &state,
                None
            )),
            &json!({"op": "net.disconnect", "ssid": "Active"})
        );
        assert_eq!(
            center.activate_hit(
                &ControlHit::NetworkDisconnect("Open".to_string()),
                &state,
                None
            ),
            ActionOutcome::default()
        );
        assert_eq!(
            only_message(&center.activate_hit(
                &ControlHit::NetworkRow("Open".to_string()),
                &state,
                None
            )),
            &json!({"op": "net.connect", "ssid": "Open", "password": ""})
        );
        center.password_input = "stale".to_string();
        assert_eq!(
            center.activate_hit(&ControlHit::NetworkRow("Home".to_string()), &state, None),
            ActionOutcome::default()
        );
        assert_eq!(center.password_for, "Home");
        assert!(center.password_input.is_empty());

        center.password_input = "secret".to_string();
        assert_eq!(
            center.activate_hit(&ControlHit::PasswordCancel, &state, None),
            ActionOutcome::default()
        );
        assert!(center.password_for.is_empty());
        assert!(center.password_input.is_empty());

        center.password_for = "Home".to_string();
        center.password_input = "secret".to_string();
        assert_eq!(
            only_message(&center.activate_hit(&ControlHit::PasswordConnect, &state, None)),
            &json!({"op": "net.connect", "ssid": "Home", "password": "secret"})
        );
        assert!(center.password_for.is_empty());
        assert!(center.password_input.is_empty());

        state.net_connecting = "Other".to_string();
        center.password_for = "Home".to_string();
        center.password_input = "secret".to_string();
        assert_eq!(
            center.activate_hit(&ControlHit::PasswordConnect, &state, None),
            ActionOutcome::default()
        );
        assert!(center.password_for.is_empty());
        assert!(center.password_input.is_empty());
        assert_eq!(
            center.activate_hit(&ControlHit::NetworkRow("Open".to_string()), &state, None),
            ActionOutcome::default()
        );
        state.net_connecting.clear();

        assert_eq!(
            center.activate_hit(
                &ControlHit::NetworkForget("Home".to_string()),
                &state,
                None
            ),
            ActionOutcome::default()
        );
        assert_eq!(
            only_message(&center.activate_hit(
                &ControlHit::NetworkForget("Active".to_string()),
                &state,
                None
            )),
            &json!({"op": "net.forget", "ssid": "Active"})
        );
    }

    #[test]
    fn slider_queue_coalesces_and_flushes_at_deadline() {
        let start = Instant::now();
        let mut queue = SliderQueue::new(100);
        assert_eq!(queue.next_due(), None);
        assert!(queue.flush_due(start).is_empty());
        assert_eq!(
            queue.queue(ControlSlider::Volume, 0.2, start),
            Duration::from_millis(30)
        );
        let deadline = start + Duration::from_millis(30);
        assert_eq!(queue.next_due(), Some(deadline));
        assert_eq!(
            queue.queue(ControlSlider::Volume, 0.6, start + Duration::from_millis(10)),
            Duration::from_millis(20)
        );
        assert_eq!(queue.next_due(), Some(deadline));
        assert!(queue.flush_due(start + Duration::from_millis(29)).is_empty());
        assert_eq!(
            queue.flush_due(deadline),
            vec![json!({"op": "audio.setVol", "value": 60, "seq": 101})]
        );
        assert_eq!(queue.next_due(), None);
        assert!(queue.flush_due(start + Duration::from_secs(1)).is_empty());

        queue.queue(ControlSlider::Brightness, 0.5, start + Duration::from_secs(1));
        queue.queue(ControlSlider::Mic, 0.3, start + Duration::from_secs(1));
        assert_eq!(
            queue.flush_all(),
            vec![
                json!({"op": "brightness.set", "value": 0.5}),
                json!({"op": "audio.setMicVol", "value": 30, "seq": 102}),
            ]
        );
        assert_eq!(queue.next_due(), None);
        assert!(queue.flush_all().is_empty());
    }

    #[test]
    fn slider_queue_orders_streams_deterministically_with_sequences() {
        let start = Instant::now();
        let mut queue = SliderQueue::new(500);
        queue.queue(ControlSlider::Stream(2), 0.3, start);
        queue.queue(ControlSlider::Stream(1), 0.4, start);
        queue.queue(ControlSlider::Volume, 0.5, start);
        queue.queue(ControlSlider::Brightness, 0.5, start);
        queue.queue(ControlSlider::Stream(2), 0.8, start);
        queue.queue(ControlSlider::Mic, 0.9, start);
        assert_eq!(
            queue.flush_due(start + Duration::from_millis(30)),
            vec![
                json!({"op": "audio.setStreamVol", "id": 2, "value": 80, "seq": 503}),
                json!({"op": "audio.setStreamVol", "id": 1, "value": 40, "seq": 501}),
                json!({"op": "audio.setVol", "value": 50, "seq": 502}),
                json!({"op": "brightness.set", "value": 0.5}),
                json!({"op": "audio.setMicVol", "value": 90, "seq": 504}),
            ]
        );
        queue.queue(ControlSlider::Volume, 0.1, start + Duration::from_secs(1));
        queue.queue(ControlSlider::Mic, 0.2, start + Duration::from_secs(1));
        assert_eq!(
            queue.flush_all(),
            vec![
                json!({"op": "audio.setVol", "value": 10, "seq": 505}),
                json!({"op": "audio.setMicVol", "value": 20, "seq": 506}),
            ]
        );
    }

    #[test]
    fn slider_queue_keeps_final_value_and_monotonic_sequences() {
        let start = Instant::now();
        let mut queue = SliderQueue::new(900);
        queue.queue(ControlSlider::Volume, 0.2, start);
        queue.queue(ControlSlider::Volume, 0.4, start + Duration::from_millis(5));
        queue.queue(ControlSlider::Volume, 0.8, start + Duration::from_millis(10));
        queue.queue(ControlSlider::Brightness, 0.5, start + Duration::from_millis(12));
        assert_eq!(
            queue.flush_due(start + Duration::from_millis(30)),
            vec![
                json!({"op": "audio.setVol", "value": 80, "seq": 902}),
                json!({"op": "brightness.set", "value": 0.5}),
            ]
        );
        queue.queue(ControlSlider::Volume, 0.9, start + Duration::from_millis(40));
        assert_eq!(
            queue.flush_all(),
            vec![json!({"op": "audio.setVol", "value": 90, "seq": 903})]
        );
    }

    #[test]
    fn slider_drag_counter_clamps_at_zero_and_saturates() {
        assert_eq!(apply_slider_drag_delta(0, -1), 0);
        assert_eq!(apply_slider_drag_delta(2, -1), 1);
        assert_eq!(apply_slider_drag_delta(0, 1), 1);
        assert_eq!(apply_slider_drag_delta(i64::MAX, 1), i64::MAX);
        assert_eq!(apply_slider_drag_delta(i64::MIN, -1), 0);
    }

    fn pixmap_has_pixels(pixmap: &Pixmap) -> bool {
        (0..pixmap.height()).any(|y| {
            (0..pixmap.width()).any(|x| {
                pixmap
                    .pixel(x, y)
                    .map(|pixel| pixel.alpha() > 0)
                    .unwrap_or(false)
            })
        })
    }

    fn assert_pixel_color(pixmap: &Pixmap, x: f32, y: f32, color: Color) {
        let px = x.round() as u32;
        let py = y.round() as u32;
        let pixel = pixmap.pixel(px, py).expect("pixel in bounds");
        assert_eq!(pixel.alpha(), 255, "pixel at {px},{py} must be opaque");
        assert_eq!(
            (pixel.red(), pixel.green(), pixel.blue()),
            (color.r, color.g, color.b),
            "pixel at {px},{py}"
        );
    }

    #[test]
    fn draw_control_center_renders_card_and_reuses_pixmap() {
        let now = Instant::now();
        let mut state = daemon();
        state.audio.vol = 55;
        state.audio.mic_vol = 25;
        state.brightness_available = true;
        state.brightness = 0.4;
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = Theme::default();
        let mut center = ControlCenter::default();

        let (first, layout) = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now,
            None,
        );
        assert_eq!(first.width(), (layout.card_width * 1.0).round() as u32);
        assert_eq!(first.height(), (layout.card_height * 1.0).round() as u32);
        assert!(pixmap_has_pixels(&first));
        assert_eq!(first.pixel(0, 0).unwrap().alpha(), 0);
        assert!(
            first
                .pixel(first.width() / 2, first.height() / 2)
                .unwrap()
                .alpha()
                > 0
        );

        let (second, layout_two) = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now,
            Some(first),
        );
        assert_eq!(
            second.width(),
            (layout_two.card_width * 1.0).round() as u32
        );
        assert_eq!(
            second.height(),
            (layout_two.card_height * 1.0).round() as u32
        );
        assert!(pixmap_has_pixels(&second));

        let (scaled, scaled_layout) = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            2.0,
            now,
            Some(second),
        );
        assert_eq!(
            scaled.width(),
            (scaled_layout.card_width * 2.0).round() as u32
        );
        assert_eq!(
            scaled.height(),
            (scaled_layout.card_height * 2.0).round() as u32
        );
        assert!(pixmap_has_pixels(&scaled));
    }

    #[test]
    fn draw_control_center_handles_missing_app_and_brightness() {
        let now = Instant::now();
        let state = daemon();
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = Theme::default();
        let mut center = ControlCenter::default();
        center.volume_expanded = true;

        let (pixmap, layout) = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now,
            None,
        );
        assert_eq!(pixmap.width(), layout.card_width.round() as u32);
        assert_eq!(pixmap.height(), layout.card_height.round() as u32);
        assert!(layout.brightness_y.is_none());
        assert!(pixmap_has_pixels(&pixmap));

        let mut expanded = daemon();
        expanded.brightness_available = true;
        expanded.brightness = 0.3;
        expanded.audio.streams.push(stream(4, "App", 0.5, false));
        let mut expanded_center = ControlCenter::default();
        expanded_center.volume_expanded = true;
        let (expanded_pixmap, expanded_layout) = draw_control_center(
            &expanded,
            &mut expanded_center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now + Duration::from_secs(1),
            None,
        );
        assert_eq!(
            expanded_pixmap.height(),
            expanded_layout.card_height.round() as u32
        );
        assert!(expanded_layout.app_shown);
        assert!(pixmap_has_pixels(&expanded_pixmap));
    }

    #[test]
    fn draw_control_center_slider_rows_match_layout_hits() {
        let now = Instant::now();
        let mut state = daemon();
        state.audio.vol = 65;
        state.audio.mic_vol = 35;
        state.brightness_available = true;
        state.brightness = 0.5;
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = Theme::default();
        let mut center = ControlCenter::default();
        let (_pixmap, layout) = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now,
            None,
        );

        for (id, y) in [
            (ControlSlider::Volume, layout.volume_y),
            (ControlSlider::Mic, layout.mic_y),
            (
                ControlSlider::Brightness,
                layout.brightness_y.expect("brightness row"),
            ),
        ] {
            let rect = layout.slider_rect(id).expect("slider rect");
            approx(rect.y, layout.margin + y);
            assert_eq!(rect.h, 36.0);
            let cx = rect.x + rect.w / 2.0;
            let cy = rect.y + rect.h / 2.0;
            assert_eq!(layout.hit_at(cx, cy), Some(ControlHit::Slider(id)));
            assert_eq!(
                layout.hit_rect_at(cx, cy),
                Some((ControlHit::Slider(id), rect))
            );
            assert!(layout.slider_fraction(id, rect.x + rect.w * 0.65).is_some());
        }
        let header_settings = layout
            .hit_rect_at(layout.margin + 15.0, layout.margin + 15.0)
            .expect("settings hit");
        assert_eq!(
            header_settings.0,
            ControlHit::Header(HeaderButton::Settings)
        );
        let header_edit = layout
            .hit_rect_at(layout.margin + 49.0, layout.margin + 15.0)
            .expect("edit hit");
        assert_eq!(header_edit.0, ControlHit::Header(HeaderButton::Edit));
        let header_power = layout
            .hit_rect_at(
                layout.margin + layout.content_width - 15.0,
                layout.margin + 15.0,
            )
            .expect("power hit");
        assert_eq!(header_power.0, ControlHit::Header(HeaderButton::Power));

        state.brightness_available = false;
        let no_brightness = ControlCenter::default().layout(&state, 900.0, 1.0);
        assert!(no_brightness.brightness_y.is_none());
        assert!(no_brightness.slider_rect(ControlSlider::Brightness).is_none());
    }

    #[test]
    fn draw_control_center_draws_expanded_app_volume_card() {
        let now = Instant::now();
        let mut state = daemon();
        state.audio.streams.push(stream(7, "Music", 0.5, false));
        state.audio.streams.push(stream(8, "Video", 0.2, true));
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = Theme::default();
        let mut center = ControlCenter::default();
        center.volume_expanded = true;
        let _ = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now,
            None,
        );
        let (pixmap, layout) = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now + DURATION_PANEL_HEIGHT,
            None,
        );
        assert!(layout.app_shown);
        let app_y = layout.app_y.expect("app card position");
        let app_top = layout.margin + app_y;
        assert_pixel_color(
            &pixmap,
            layout.margin + layout.content_width - 20.0,
            app_top + 20.0,
            theme.surface_container_highest,
        );
        let row_start = app_top + 10.0 + LABEL_HEIGHTS + 8.0;
        assert_pixel_color(
            &pixmap,
            layout.margin + 10.0 + 17.0 - 12.0,
            row_start + 4.0 + 17.0 + 10.0,
            theme.secondary_container,
        );
        assert_pixel_color(
            &pixmap,
            layout.margin + 10.0 + 17.0 - 12.0,
            row_start + 42.0 + 8.0 + 4.0 + 17.0 + 10.0,
            theme.error_container,
        );
        assert!(layout.slider_rect(ControlSlider::Stream(7)).is_some());
        assert!(layout.slider_rect(ControlSlider::Stream(8)).is_some());
        assert!(pixmap_has_pixels(&pixmap));
    }

    #[test]
    fn draw_control_center_draws_edit_controls_and_unused_tiles() {
        let now = Instant::now();
        let state = daemon();
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = Theme::default();
        let mut center = ControlCenter::default();
        center.editing = true;
        let _ = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now,
            None,
        );
        let (pixmap, layout) = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now + DURATION_PANEL_HEIGHT,
            None,
        );
        assert!(layout.unused_shown);
        assert!(layout.unused_height > 0.0);
        assert!(!layout.empty_slots.is_empty());
        let wifi_tile = Tile::new(TileId::Wifi, 2, 0);
        let tile_rect = layout.tile_rect(&wifi_tile).expect("tile rect");
        assert_pixel_color(
            &pixmap,
            tile_rect.x + 11.0,
            tile_rect.y + 11.0 + 9.0,
            theme.secondary_container,
        );
        assert_pixel_color(
            &pixmap,
            tile_rect.x + tile_rect.w - 11.0,
            tile_rect.y + tile_rect.h - 11.0 + 9.0,
            theme.secondary_container,
        );
        let unused_top = layout.unused_y.expect("unused position");
        assert_pixel_color(
            &pixmap,
            layout.margin + 10.0,
            layout.margin + unused_top + layout.tile_slot_size / 2.0,
            theme.surface_container_highest,
        );
        assert!(pixmap_has_pixels(&pixmap));
    }

    #[test]
    fn draw_control_center_tracks_tile_enter_and_exit_transitions() {
        let now = Instant::now();
        let state = daemon();
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = Theme::default();
        let mut center = ControlCenter::default();
        let _ = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now,
            None,
        );
        assert!(center.tile_snapshots.contains_key(&TileId::Bluetooth));
        assert!(center.tile_snapshots.contains_key(&TileId::Wifi));
        assert!(center.tile_enter.is_empty());

        assert!(center.add_tile(TileId::Dnd));
        let enter_at = now + Duration::from_millis(20);
        let _ = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            enter_at,
            None,
        );
        assert_eq!(center.tile_enter.get(&TileId::Dnd), Some(&enter_at));
        assert!(center.tile_snapshots.contains_key(&TileId::Dnd));
        assert!(center.animating(enter_at));
        assert!(center.animating(enter_at + Duration::from_millis(349)));
        assert!(!center.animating(enter_at + DURATION_FAST_SPATIAL));

        let settled = enter_at + DURATION_FAST_SPATIAL;
        let _ = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            settled,
            None,
        );
        assert!(!center.tile_enter.contains_key(&TileId::Dnd));
        assert!(!center.animating(settled));

        assert!(center.remove_tile(TileId::Dnd));
        let remove_at = settled + Duration::from_millis(20);
        let _ = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            remove_at,
            None,
        );
        assert!(!center.tile_snapshots.contains_key(&TileId::Dnd));
        assert!(center
            .exiting_tiles
            .iter()
            .any(|exit| exit.snapshot.tile.id == TileId::Dnd));
        assert!(center.animating(remove_at));
        assert!(center.animating(remove_at + Duration::from_millis(349)));
        assert!(!center.animating(remove_at + DURATION_FAST_SPATIAL));

        let exit_done = remove_at + DURATION_FAST_SPATIAL;
        let _ = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            exit_done,
            None,
        );
        assert!(center.exiting_tiles.is_empty());
        assert!(!center.animating(exit_done));
    }

    fn region_has_color(
        pixmap: &Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: Color,
    ) -> bool {
        let x0 = x.max(0.0).floor() as u32;
        let y0 = y.max(0.0).floor() as u32;
        let x1 = ((x + w).ceil() as u32).min(pixmap.width());
        let y1 = ((y + h).ceil() as u32).min(pixmap.height());
        (y0..y1).any(|py| {
            (x0..x1).any(|px| {
                pixmap
                    .pixel(px, py)
                    .map(|pixel| {
                        pixel.alpha() == 255
                            && pixel.red() == color.r
                            && pixel.green() == color.g
                            && pixel.blue() == color.b
                    })
                    .unwrap_or(false)
            })
        })
    }

    #[test]
    fn draw_control_center_draws_ethernet_network_panel() {
        let now = Instant::now();
        let mut state = daemon();
        state.net_eth = vec![
            eth("eth0", "connected"),
            eth("eth1", "disconnected"),
        ];
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = Theme::default();
        let mut center = ControlCenter::default();
        center.net_expanded = true;
        let _ = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now,
            None,
        );
        let (pixmap, layout) = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now + DURATION_NET_PANEL,
            None,
        );
        assert!(layout.net_shown);
        assert!(layout.net_height > 0.0);
        let net_top = layout.net_y.expect("network panel top");
        let panel_right = layout.margin + layout.content_width - 5.0;
        let panel_mid = layout.content_y + net_top + layout.net_height / 2.0;
        assert_pixel_color(
            &pixmap,
            panel_right,
            panel_mid,
            theme.surface_container_highest,
        );
        let plan = layout.net_plan.as_ref().expect("network plan");
        assert_eq!(plan.eth_row_ys.len(), 1);
        let inner_x = layout.margin + 10.0;
        let inner_width = layout.content_width - 20.0;
        let toggle_x = inner_x + inner_width - 4.0 - 52.0;
        let row_y = layout.content_y + plan.eth_row_ys[0];
        assert_pixel_color(
            &pixmap,
            toggle_x + 10.0,
            row_y + 2.0 + 15.0,
            theme.primary,
        );
        assert_pixel_color(
            &pixmap,
            toggle_x + 27.0,
            row_y + 2.0 + 15.0,
            theme.on_primary,
        );
        let row_pixel = pixmap
            .pixel((inner_x + 4.0) as u32, (row_y + 17.0) as u32)
            .expect("ethernet row pixel");
        assert_eq!(row_pixel.alpha(), 255);
        assert_ne!(
            (row_pixel.red(), row_pixel.green(), row_pixel.blue()),
            (
                theme.surface_container_highest.r,
                theme.surface_container_highest.g,
                theme.surface_container_highest.b,
            )
        );
    }

    #[test]
    fn draw_control_center_draws_wifi_rows_and_actions() {
        let now = Instant::now();
        let mut state = daemon();
        state.net_wifi_present = true;
        state.net_radio = "enabled".to_string();
        state.net_networks = vec![
            wifi("Home", 60, true, true),
            wifi("Guest", 40, true, false),
            wifi("Open", 20, false, false),
        ];
        state.net_known_ssids = vec!["Home".to_string(), "Open".to_string()];
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = Theme::default();
        let mut center = ControlCenter::default();
        center.net_expanded = true;
        let _ = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now,
            None,
        );
        let (pixmap, layout) = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now + DURATION_NET_PANEL,
            None,
        );
        assert!(layout.net_shown);
        let list = layout.net_list_rect.expect("network list rect");
        assert!(list.h > 0.0);
        assert!(region_has_color(
            &pixmap,
            list.x,
            list.y,
            list.w,
            list.h,
            theme.primary,
        ));
        assert!(region_has_color(
            &pixmap,
            list.x,
            list.y,
            list.w,
            list.h,
            theme.on_surface_variant,
        ));
        assert!(pixmap_has_pixels(&pixmap));
    }

    #[test]
    fn draw_control_center_draws_password_prompt_and_buttons() {
        let now = Instant::now();
        let mut state = daemon();
        state.net_wifi_present = true;
        state.net_radio = "enabled".to_string();
        state.net_networks = vec![wifi("Home", 60, true, false)];
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = Theme::default();
        let mut center = ControlCenter::default();
        center.net_expanded = true;
        center.password_for = "Home".to_string();
        center.password_input = "secret".to_string();
        let _ = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now,
            None,
        );
        let (pixmap, layout) = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now + DURATION_NET_PANEL,
            None,
        );
        let plan = layout.net_plan.as_ref().expect("network plan");
        let prompt_y = plan.prompt_y.expect("password prompt");
        let inner_x = layout.margin + 10.0;
        let inner_width = layout.content_width - 20.0;
        let input_y = layout.content_y + prompt_y + LABEL_HEIGHTS + 6.0;
        assert_pixel_color(
            &pixmap,
            inner_x + inner_width - 5.0,
            input_y + 15.0,
            theme.secondary_container,
        );
        let connect_x = inner_x + inner_width - 76.0;
        let connect_y = input_y + 30.0 + 6.0;
        assert_pixel_color(
            &pixmap,
            connect_x + 20.0,
            connect_y + 4.0,
            theme.primary,
        );
        assert!(pixmap_has_pixels(&pixmap));
    }

    #[test]
    fn draw_control_center_draws_network_status_and_advances_connecting_step() {
        let now = Instant::now();
        let mut state = daemon();
        state.net_wifi_present = true;
        state.net_radio = "enabled".to_string();
        state.net_scanning = true;
        state.net_last_error = "Connection failed".to_string();
        state.net_connecting = "Home".to_string();
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = Theme::default();
        let mut center = ControlCenter::default();
        center.net_expanded = true;
        let _ = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now,
            None,
        );
        let _ = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now + DURATION_NET_PANEL,
            None,
        );
        assert_eq!(center.connecting_step, 0);
        let _ = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now + Duration::from_millis(250),
            None,
        );
        assert_eq!(center.connecting_step, 1);
        let _ = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now + Duration::from_millis(500),
            None,
        );
        assert_eq!(center.connecting_step, 2);
        let _ = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now + Duration::from_millis(1250),
            None,
        );
        assert_eq!(center.connecting_step, 0);
        state.net_connecting.clear();
        state.net_scanning = false;
        let (pixmap, mut layout) = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now + Duration::from_millis(1500),
            None,
        );
        assert_eq!(center.connecting_step, 0);
        assert_eq!(layout.net_plan.as_mut().map(|plan| plan.card_h.is_finite()), Some(true));
        assert!(pixmap_has_pixels(&pixmap));
    }

    #[test]
    fn draw_control_center_clips_scrolled_network_list() {
        let now = Instant::now();
        let mut state = daemon();
        state.net_wifi_present = true;
        state.net_radio = "enabled".to_string();
        state.net_networks = (0..10)
            .map(|index| wifi(&format!("Net{index}"), 50, false, false))
            .collect();
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = Theme::default();
        let mut center = ControlCenter::default();
        center.net_expanded = true;
        center.net_scroll = 60.0;
        let _ = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now,
            None,
        );
        let (pixmap, layout) = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now + DURATION_NET_PANEL,
            None,
        );
        assert!(layout.net_scroll > 0.0);
        let list = layout.net_list_rect.expect("network list rect");
        assert!(region_has_color(
            &pixmap,
            list.x,
            list.y,
            list.w,
            list.h,
            theme.on_surface_variant,
        ));
        assert!(pixmap_has_pixels(&pixmap));
    }

    #[test]
    fn draw_control_center_renders_dragged_tile_and_drag_target() {
        let now = Instant::now();
        let state = daemon();
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = Theme::default();
        let mut center = ControlCenter::default();
        center.editing = true;
        let (_, layout) = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now,
            None,
        );
        let slot_size = layout.tile_slot_size;
        let gap = layout.tile_step - layout.tile_slot_size;
        center.begin_tile_drag(TileId::Bluetooth, 120.0, 120.0);
        center.update_tile_drag(120.0 + layout.tile_step, 120.0, slot_size, gap);
        let (pixmap, dragged_layout) = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now + Duration::from_millis(16),
            None,
        );
        assert!(dragged_layout.drag_target_rect.is_some());
        let (dx, dy) = center.drag_offset();
        approx(dx, layout.tile_step);
        approx(dy, 0.0);
        assert!(pixmap_has_pixels(&pixmap));
    }

    #[test]
    fn control_radius_tracks_corner_radius_setting() {
        let mut theme = Theme::default();
        for corner in [0.0, 4.0, 16.0, 32.0] {
            theme.corner = corner;
            let shape_full = theme.shape_full();
            for (w, h) in [(30.0_f32, 30.0_f32), (52.0, 30.0), (73.5, 73.5), (120.0, 34.0), (120.0, 120.0)] {
                let expected = shape_full.min(w.min(h) / 2.0).max(0.0);
                approx(control_radius(&theme, w, h), expected);
            }
        }
        theme.corner = 0.0;
        approx(control_radius(&theme, 120.0, 120.0), 0.0);
        theme.corner = 4.0;
        approx(control_radius(&theme, 120.0, 120.0), 8.0);
        theme.corner = 16.0;
        approx(control_radius(&theme, 120.0, 120.0), 32.0);
        theme.corner = 32.0;
        approx(control_radius(&theme, 120.0, 120.0), 60.0);

        let now = Instant::now();
        let state = daemon();
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let mut center = ControlCenter::default();
        let mut square_theme = Theme::default();
        square_theme.corner = 0.0;
        let (square, _) = draw_control_center(
            &state,
            &mut center,
            &square_theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now,
            None,
        );
        assert!(square.pixel(0, 0).unwrap().alpha() > 0);
        let mut center_round = ControlCenter::default();
        let round_theme = Theme::default();
        let (round, _) = draw_control_center(
            &state,
            &mut center_round,
            &round_theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            now,
            None,
        );
        assert_eq!(round.pixel(0, 0).unwrap().alpha(), 0);
    }

    #[test]
    fn qt_darker_darkens_hsv_value_and_preserves_alpha() {
        let red = Color::rgba(255, 0, 0, 100);
        let dark_red = qt_darker(red, 2.0);
        assert_eq!((dark_red.r, dark_red.g, dark_red.b, dark_red.a), (128, 0, 0, 100));

        let gray = Color::rgba(200, 200, 200, 255);
        let dark_gray = qt_darker(gray, 1.25);
        assert_eq!(
            (dark_gray.r, dark_gray.g, dark_gray.b, dark_gray.a),
            (160, 160, 160, 255)
        );

        let black = Color::rgba(0, 0, 0, 200);
        let dark_black = qt_darker(black, 1.15);
        assert_eq!(
            (dark_black.r, dark_black.g, dark_black.b, dark_black.a),
            (0, 0, 0, 200)
        );

        let primary = Color::rgba(203, 196, 203, 255);
        let darker = qt_darker(primary, 1.15);
        assert!(darker.r < primary.r);
        assert!(darker.g < primary.g);
        assert!(darker.b < primary.b);
        assert_eq!(darker.a, 255);
        assert_eq!(qt_darker(primary, 0.0), Color::TRANSPARENT);
    }

    #[test]
    fn round_control_press_release_scale_and_state_layer_timing() {
        let now = Instant::now();
        let state = daemon();
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = Theme::default();
        let mut center = ControlCenter::default();
        let hit = ControlHit::Header(HeaderButton::Settings);
        let key = hit_key(&hit);

        let _ = draw_control_center(&state, &mut center, &theme, &fonts, &mut icons, 900.0, 1.0, now, None);
        approx(center.scalar_anims[&format!("{key}:scale")].to, 1.0);
        approx(center.scalar_anims[&format!("{key}:state-opacity")].to, 0.0);

        let press_at = now + Duration::from_millis(10);
        center.hover = Some(hit.clone());
        center.pressed = Some(hit.clone());
        center.start_ripple(&key, 5.0, 5.0, press_at);
        let _ = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            press_at,
            None,
        );
        let scale = &center.scalar_anims[&format!("{key}:scale")];
        approx(scale.to, 0.93);
        assert_eq!(scale.duration, DURATION_FAST_SPATIAL);
        approx(scale.eval(press_at), 1.0);
        approx(scale.eval(press_at + DURATION_FAST_SPATIAL), 0.93);
        let opacity = &center.scalar_anims[&format!("{key}:state-opacity")];
        approx(opacity.to, 0.08);
        assert_eq!(opacity.duration, DURATION_DEFAULT_EFFECTS);
        approx(opacity.eval(press_at + DURATION_DEFAULT_EFFECTS), 0.08);
        let state_color = &center.color_anims[&format!("{key}:state-color")];
        assert_eq!(state_color.duration, DURATION_SLOW_EFFECTS);
        let (_, _, _, alpha) = center.ripple(&key, 30.0, 30.0, press_at, true).unwrap();
        approx(alpha, 0.1);
        assert!(center.animating(press_at));

        let release_at = press_at + DURATION_FAST_SPATIAL;
        center.hover = None;
        center.pressed = None;
        let _ = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            release_at,
            None,
        );
        let scale = &center.scalar_anims[&format!("{key}:scale")];
        approx(scale.to, 1.0);
        approx(scale.eval(release_at), 0.93);
        approx(scale.eval(release_at + DURATION_FAST_SPATIAL), 1.0);
    }

    #[test]
    fn round_control_reveal_animates_from_hidden_state() {
        let now = Instant::now();
        let state = daemon();
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = Theme::default();
        let mut center = ControlCenter::default();
        let _ = draw_control_center(&state, &mut center, &theme, &fonts, &mut icons, 900.0, 1.0, now, None);
        for hit in [
            ControlHit::TileRemove(TileId::Bluetooth),
            ControlHit::TileResize(TileId::Bluetooth),
        ] {
            let key = hit_key(&hit);
            approx(center.scalar_anims[&format!("{key}:reveal-opacity")].to, 0.0);
            approx(center.scalar_anims[&format!("{key}:scale")].to, 0.6);
        }

        let edit_at = now + Duration::from_millis(10);
        center.editing = true;
        let _ = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            edit_at,
            None,
        );
        for hit in [
            ControlHit::TileRemove(TileId::Bluetooth),
            ControlHit::TileResize(TileId::Bluetooth),
        ] {
            let key = hit_key(&hit);
            let opacity = &center.scalar_anims[&format!("{key}:reveal-opacity")];
            approx(opacity.from, 0.0);
            approx(opacity.to, 1.0);
            assert_eq!(opacity.duration, DURATION_FAST_EFFECTS);
            approx(opacity.eval(edit_at + DURATION_FAST_EFFECTS), 1.0);
            let scale = &center.scalar_anims[&format!("{key}:scale")];
            approx(scale.from, 0.6);
            approx(scale.to, 1.0);
            assert_eq!(scale.duration, DURATION_FAST_SPATIAL);
            approx(scale.eval(edit_at + DURATION_FAST_SPATIAL), 1.0);
        }
        assert!(center.animating(edit_at));
    }

    #[test]
    fn unused_tile_press_scale_stays_at_0_95() {
        let now = Instant::now();
        let state = daemon();
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = Theme::default();
        let mut center = ControlCenter::default();
        center.editing = true;
        let _ = draw_control_center(&state, &mut center, &theme, &fonts, &mut icons, 900.0, 1.0, now, None);
        let settle = now + DURATION_PANEL_HEIGHT;
        let _ = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            settle,
            None,
        );
        approx(center.scalar_anims["unused:dnd:scale"].to, 1.0);

        let press_at = settle + Duration::from_millis(10);
        center.pressed = Some(ControlHit::UnusedTile(TileId::Dnd));
        let _ = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            press_at,
            None,
        );
        let scale = &center.scalar_anims["unused:dnd:scale"];
        approx(scale.to, 0.95);
        assert_eq!(scale.duration, DURATION_FAST_SPATIAL);
        approx(scale.eval(press_at + DURATION_FAST_SPATIAL), 0.95);
    }

    #[test]
    fn ripple_fade_starts_only_after_expansion_or_release() {
        let mut center = ControlCenter::default();
        let start = Instant::now();
        center.start_ripple("held", 5.0, 5.0, start);
        let (_, _, radius, alpha) = center.ripple("held", 30.0, 30.0, start, true).unwrap();
        approx(radius, 0.0);
        approx(alpha, 0.1);
        let end_radius = ripple_end_radius(5.0, 5.0, 30.0, 30.0);
        let (_, _, mid_radius, mid_alpha) =
            center.ripple("held", 30.0, 30.0, start + DURATION_RIPPLE / 2, true).unwrap();
        assert!(mid_radius > 0.0 && mid_radius < end_radius);
        approx(mid_alpha, 0.1);
        let (_, _, full_radius, full_alpha) =
            center.ripple("held", 30.0, 30.0, start + DURATION_RIPPLE, true).unwrap();
        approx(full_radius, end_radius);
        approx(full_alpha, 0.1);
        assert!(center.ripples["held"].fade_start.is_none());

        center.start_ripple("early", 5.0, 5.0, start);
        let (_, _, _, early_alpha) =
            center.ripple("early", 30.0, 30.0, start + Duration::from_millis(100), false).unwrap();
        approx(early_alpha, 0.1);
        assert!(center.ripples["early"].fade_start.is_none());
        let _ = center.ripple("early", 30.0, 30.0, start + Duration::from_millis(200), false);
        assert!(center.ripples["early"].fade_start.is_none());

        let fade_start = start + DURATION_RIPPLE;
        let (_, _, fade_radius, fade_alpha) =
            center.ripple("early", 30.0, 30.0, fade_start, false).unwrap();
        approx(fade_radius, end_radius);
        approx(fade_alpha, 0.1);
        assert_eq!(center.ripples["early"].fade_start, Some(fade_start));
        let (_, _, _, fading_alpha) = center
            .ripple("early", 30.0, 30.0, fade_start + DURATION_SLOW_EFFECTS / 2, false)
            .unwrap();
        assert!(fading_alpha > 0.0 && fading_alpha < 0.1);
        assert!(center
            .ripple("early", 30.0, 30.0, fade_start + DURATION_SLOW_EFFECTS, false)
            .is_none());
        assert!(!center.ripples.contains_key("early"));
    }

    #[test]
    fn eth_toggle_stroke_matches_qml_endpoints() {
        let check = eth_toggle_stroke(false, true);
        approx(check[0].0, 0.15);
        approx(check[0].1, 0.5);
        approx(check[1].0, 0.4);
        approx(check[1].1, 0.7);
        approx(check[2].0, 0.4);
        approx(check[2].1, 0.7);
        approx(check[3].0, 0.85);
        approx(check[3].1, 0.2);

        let cross = eth_toggle_stroke(false, false);
        approx(cross[0].0, 0.15);
        approx(cross[0].1, 0.15);
        approx(cross[1].0, 0.85);
        approx(cross[1].1, 0.85);
        approx(cross[2].0, 0.15);
        approx(cross[2].1, 0.85);
        approx(cross[3].0, 0.85);
        approx(cross[3].1, 0.15);

        let pressed_check = eth_toggle_stroke(true, true);
        approx(pressed_check[0].0, 0.2);
        approx(pressed_check[0].1, 0.5);
        approx(pressed_check[1].0, 0.4);
        approx(pressed_check[1].1, 0.5);
        approx(pressed_check[2].0, 0.4);
        approx(pressed_check[2].1, 0.5);
        approx(pressed_check[3].0, 0.8);
        approx(pressed_check[3].1, 0.5);

        let pressed_cross = eth_toggle_stroke(true, false);
        approx(pressed_cross[0].0, 0.2);
        approx(pressed_cross[1].0, 0.8);
        approx(pressed_cross[2].0, 0.2);
        approx(pressed_cross[3].0, 0.8);
        approx(pressed_cross[0].1, 0.5);
        approx(pressed_cross[3].1, 0.5);
    }

    #[test]
    fn eth_toggle_colors_animate_slow_effects_and_overlay_only_handle() {
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = Theme::default();
        let hit = ControlHit::EthernetToggle("eth0".to_string());
        assert!(!hit_has_ripple(&hit));
        let start = Instant::now();
        let rect = Rect::new(0.0, 0.0, 52.0, 30.0);

        let mut center = ControlCenter::default();
        let pixmap = {
            let mut painter = Painter::new(Pixmap::new(52, 30).unwrap(), 1.0, &fonts, &mut icons);
            draw_eth_toggle(&mut painter, &mut center, &theme, &hit, rect, true, true, 1.0, start, 1.0);
            painter.into_pixmap()
        };
        assert_pixel_color(&pixmap, 10.0, 15.0, theme.primary);
        assert_pixel_color(&pixmap, 26.0, 15.0, theme.on_primary);

        center.hover = Some(hit.clone());
        let hover_start = start + Duration::from_millis(10);
        {
            let mut painter = Painter::new(Pixmap::new(52, 30).unwrap(), 1.0, &fonts, &mut icons);
            draw_eth_toggle(&mut painter, &mut center, &theme, &hit, rect, true, true, 1.0, hover_start, 1.0);
        }
        let hover_settle = hover_start + DURATION_DEFAULT_EFFECTS;
        let pixmap = {
            let mut painter = Painter::new(Pixmap::new(52, 30).unwrap(), 1.0, &fonts, &mut icons);
            draw_eth_toggle(&mut painter, &mut center, &theme, &hit, rect, true, true, 1.0, hover_settle, 1.0);
            painter.into_pixmap()
        };
        assert_pixel_color(&pixmap, 10.0, 15.0, theme.primary);
        let handle_pixel = pixmap.pixel(26, 15).unwrap();
        assert_eq!(handle_pixel.alpha(), 255);
        assert_ne!(
            (handle_pixel.red(), handle_pixel.green(), handle_pixel.blue()),
            (theme.on_primary.r, theme.on_primary.g, theme.on_primary.b),
            "hover overlay should tint the handle only"
        );
        assert!(center.ripples.is_empty());

        let overlay = &center.scalar_anims["eth:eth0:overlay"];
        approx(overlay.to, 0.08);
        assert_eq!(overlay.duration, DURATION_DEFAULT_EFFECTS);

        center.hover = None;
        let change_at = hover_settle + Duration::from_millis(10);
        {
            let mut painter = Painter::new(Pixmap::new(52, 30).unwrap(), 1.0, &fonts, &mut icons);
            draw_eth_toggle(&mut painter, &mut center, &theme, &hit, rect, false, true, 1.0, change_at, 1.0);
        }
        for key in ["eth:eth0:track", "eth:eth0:handle-color", "eth:eth0:icon"] {
            let anim = &center.color_anims[key];
            assert_eq!(anim.duration, DURATION_SLOW_EFFECTS);
            assert_ne!(anim.from, anim.to);
            assert!(anim.active(change_at + Duration::from_millis(150)));
            assert!(!anim.active(change_at + DURATION_SLOW_EFFECTS));
        }
        let handle = &center.scalar_anims["eth:eth0:handle"];
        assert_eq!(handle.duration, DURATION_FAST_SPATIAL);
        for key in [
            "eth:eth0:stroke:start1:x",
            "eth:eth0:stroke:end1:y",
            "eth:eth0:stroke:start2:x",
            "eth:eth0:stroke:end2:y",
        ] {
            assert_eq!(
                center.scalar_anims[key].duration,
                DURATION_FAST_SPATIAL,
                "{key}"
            );
        }
        assert!(center.animating(change_at));
    }

    #[test]
    fn eth_toggle_disabled_colors_match_qml_tokens() {
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = Theme::default();
        let hit = ControlHit::EthernetToggle("eth0".to_string());
        let rect = Rect::new(0.0, 0.0, 52.0, 30.0);
        let now = Instant::now();

        let mut center = ControlCenter::default();
        let pixmap = Pixmap::new(52, 30).unwrap();
        let mut painter = Painter::new(pixmap, 1.0, &fonts, &mut icons);
        draw_eth_toggle(&mut painter, &mut center, &theme, &hit, rect, true, false, 1.0, now, 1.0);
        assert_eq!(
            center.color_anims["eth:eth0:track"].to,
            blend(theme.on_surface, 0.12)
        );
        assert_eq!(center.color_anims["eth:eth0:handle-color"].to, theme.surface);
        assert_eq!(center.color_anims["eth:eth0:icon"].to, theme.outline_role);

        let mut center = ControlCenter::default();
        let pixmap = Pixmap::new(52, 30).unwrap();
        let mut painter = Painter::new(pixmap, 1.0, &fonts, &mut icons);
        draw_eth_toggle(&mut painter, &mut center, &theme, &hit, rect, false, false, 1.0, now, 1.0);
        assert_eq!(
            center.color_anims["eth:eth0:track"].to,
            blend(theme.surface_container_highest, 0.38)
        );
        assert_eq!(
            center.color_anims["eth:eth0:handle-color"].to,
            blend(theme.on_surface, 0.12)
        );
        assert_eq!(center.color_anims["eth:eth0:icon"].to, theme.surface_container);
    }

    #[test]
    fn network_row_hover_is_immediate_and_label_color_animates() {
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = Theme::default();
        let state = daemon();
        let mut network = wifi("Open", 50, false, false);
        let hit = ControlHit::NetworkRow("Open".to_string());
        assert!(!hit_has_ripple(&hit));
        let mut center = ControlCenter::default();
        let row = Rect::new(0.0, 0.0, 300.0, 28.0);
        let now = Instant::now();

        let pixmap = Pixmap::new(300, 28).unwrap();
        let mut painter = Painter::new(pixmap, 1.0, &fonts, &mut icons);
        draw_network_row(&mut painter, &state, &mut center, &theme, &network, row, now, 1.0);
        let baseline = painter.into_pixmap();
        assert_eq!(baseline.pixel(292, 14).unwrap().alpha(), 0);
        let label_key = "network:row:Open:label";
        let label = &center.color_anims[label_key];
        assert_eq!(label.to, theme.on_surface_variant);
        assert_eq!(label.duration, DURATION_FAST_EFFECTS);

        center.hover = Some(hit);
        let pixmap = Pixmap::new(300, 28).unwrap();
        let mut painter = Painter::new(pixmap, 1.0, &fonts, &mut icons);
        draw_network_row(&mut painter, &state, &mut center, &theme, &network, row, now, 1.0);
        let hovered = painter.into_pixmap();
        assert_pixel_color(&hovered, 292.0, 14.0, theme.secondary_container);
        assert!(!center.color_anims.contains_key("network:row:Open"));

        center.hover = None;
        network.active = true;
        let change_at = now + Duration::from_millis(10);
        let pixmap = Pixmap::new(300, 28).unwrap();
        let mut painter = Painter::new(pixmap, 1.0, &fonts, &mut icons);
        draw_network_row(&mut painter, &state, &mut center, &theme, &network, row, change_at, 1.0);
        let _ = painter.into_pixmap();
        let label = &center.color_anims[label_key];
        assert_eq!(label.to, theme.on_surface);
        assert_eq!(label.duration, DURATION_FAST_EFFECTS);
        assert_ne!(label.from, label.to);
        assert!(label.active(change_at + Duration::from_millis(149)));
        assert!(!label.active(change_at + DURATION_FAST_EFFECTS));
    }

    #[test]
    fn password_buttons_use_immediate_pressed_fills_without_ripple() {
        assert!(!hit_has_ripple(&ControlHit::PasswordCancel));
        assert!(!hit_has_ripple(&ControlHit::PasswordConnect));
        let now = Instant::now();
        let mut state = daemon();
        state.net_wifi_present = true;
        state.net_radio = "enabled".to_string();
        state.net_networks = vec![wifi("Home", 60, true, false)];
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = Theme::default();
        let mut center = ControlCenter::default();
        center.net_expanded = true;
        center.password_for = "Home".to_string();
        center.password_input = "secret".to_string();
        let _ = draw_control_center(&state, &mut center, &theme, &fonts, &mut icons, 900.0, 1.0, now, None);
        let settle = now + DURATION_NET_PANEL;
        let (pixmap, layout) = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            settle,
            None,
        );
        let plan = layout.net_plan.as_ref().expect("network plan");
        let prompt_y = plan.prompt_y.expect("password prompt");
        let inner_x = layout.margin + 10.0;
        let inner_width = layout.content_width - 20.0;
        let input_y = layout.content_y + prompt_y + LABEL_HEIGHTS + 6.0;
        let buttons_y = input_y + 30.0 + 6.0;
        let cancel_x = inner_x + inner_width - 148.0;
        let connect_x = inner_x + inner_width - 76.0;
        assert_pixel_color(
            &pixmap,
            cancel_x + 6.0,
            buttons_y + 14.0,
            theme.surface_container_highest,
        );
        assert_pixel_color(
            &pixmap,
            connect_x + 6.0,
            buttons_y + 14.0,
            theme.primary,
        );

        let cancel_at = settle + Duration::from_millis(10);
        center.pressed = Some(ControlHit::PasswordCancel);
        let (pixmap, _) = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            cancel_at,
            None,
        );
        assert_pixel_color(
            &pixmap,
            cancel_x + 6.0,
            buttons_y + 14.0,
            theme.secondary_container,
        );
        assert_pixel_color(
            &pixmap,
            connect_x + 6.0,
            buttons_y + 14.0,
            theme.primary,
        );

        let connect_at = cancel_at + Duration::from_millis(10);
        center.pressed = Some(ControlHit::PasswordConnect);
        let (pixmap, _) = draw_control_center(
            &state,
            &mut center,
            &theme,
            &fonts,
            &mut icons,
            900.0,
            1.0,
            connect_at,
            None,
        );
        assert_pixel_color(
            &pixmap,
            cancel_x + 6.0,
            buttons_y + 14.0,
            theme.surface_container_highest,
        );
        assert_pixel_color(
            &pixmap,
            connect_x + 6.0,
            buttons_y + 14.0,
            qt_darker(theme.primary, 1.15),
        );
        assert!(center.ripples.is_empty());
    }
}
