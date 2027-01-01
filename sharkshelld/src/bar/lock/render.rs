use std::rc::Rc;
use std::time::Instant;

use tiny_skia::Pixmap;

use super::background::{BackgroundCache, BlurCache, LockBackground};
use super::input::{self, LayoutMetrics, LockHit, LockLayout};
use crate::bar::power::{self, PowerMenu};
use super::session::UiSession;
use crate::bar::control_center::{
    draw_control_center_with_max_height, ControlCenter, ControlLayout,
};
use crate::bar::draw::{self, Painter};
use crate::bar::icons::{Fonts, IconCache};
use crate::bar::model::{BatteryState, Color, DaemonState, Theme};
use crate::bar::osd::{
    draw_brightness_surface, draw_keyboard_brightness_surface, draw_volume_surface,
    CARD_HEIGHT as OSD_CARD_H, CARD_WIDTH as OSD_CARD_W,
};
use crate::gpu::{self, TextureKey};

const CONTROL_LAYER_ID: u64 = 3;
const VOLUME_LAYER_ID: u64 = 4;
const BRIGHTNESS_LAYER_ID: u64 = 5;
const KEYBOARD_LAYER_ID: u64 = 6;
const AVATAR_LAYER_ID: u64 = 7;

const CLOCK_PX: f32 = 96.0;
const USERNAME_PX: f32 = 14.0;
const PASSWORD_PX: f32 = 14.0;
const PASSWORD_CELL_PADDING: f32 = 5.0;
const PASSWORD_DOT_DIAMETER: f32 = 6.0;
const PASSWORD_TOGGLE_ICON_PX: f32 = 18.0;
const FAILURE_PX: f32 = 12.0;
const FAILURE_TEXT: &str = "This Password is Incorrect";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RectPx {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl RectPx {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> i32 {
        self.x.saturating_add(self.w)
    }

    pub fn bottom(self) -> i32 {
        self.y.saturating_add(self.h)
    }

    pub fn intersect(self, other: Self) -> Option<Self> {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self.right().min(other.right());
        let y1 = self.bottom().min(other.bottom());
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        Some(Self::new(x0, y0, x1 - x0, y1 - y0))
    }

    pub fn union(self, other: Self) -> Self {
        let x0 = self.x.min(other.x);
        let y0 = self.y.min(other.y);
        let x1 = self.right().max(other.right());
        let y1 = self.bottom().max(other.bottom());
        Self::new(x0, y0, x1 - x0, y1 - y0)
    }

    pub fn overlaps(self, other: Self) -> bool {
        self.intersect(other).is_some()
    }

    pub fn expand(self, margin: i32) -> Self {
        Self::new(
            self.x.saturating_sub(margin),
            self.y.saturating_sub(margin),
            self.w.saturating_add(margin.saturating_mul(2)),
            self.h.saturating_add(margin.saturating_mul(2)),
        )
    }

    pub fn clamped(self, width: u32, height: u32) -> Option<Self> {
        self.intersect(full_rect(width, height))
    }
}

pub(super) fn full_rect(width: u32, height: u32) -> RectPx {
    RectPx::new(0, 0, width.max(1) as i32, height.max(1) as i32)
}

pub(super) fn merge_rects(rects: Vec<RectPx>, width: u32, height: u32) -> Vec<RectPx> {
    let mut boxes: Vec<RectPx> = Vec::new();
    for rect in rects {
        let Some(mut next) = rect.clamped(width, height) else {
            continue;
        };
        loop {
            let Some(index) = boxes.iter().position(|existing| existing.overlaps(next)) else {
                break;
            };
            let existing = boxes.swap_remove(index);
            next = existing.union(next);
        }
        boxes.push(next);
    }
    boxes.sort_by_key(|rect| (rect.y, rect.x, rect.h, rect.w));
    boxes
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RedrawMode {
    Full,
    Partial,
}

impl Default for RedrawMode {
    fn default() -> Self {
        Self::Full
    }
}

const MAX_DAMAGE_HISTORY: usize = 32;

pub(super) struct FrameState {
    frame: Option<Pixmap>,
    base: Option<Pixmap>,
    part: Option<Pixmap>,
    last_control: Option<RectPx>,
    last_volume: Option<RectPx>,
    last_brightness: Option<RectPx>,
    last_keyboard: Option<RectPx>,
    size: (u32, u32),
    scale_bits: u32,
    gpu_mode: bool,
    valid: bool,
    frame_number: u64,
    history: Vec<(u64, RectPx)>,
}

impl Default for FrameState {
    fn default() -> Self {
        Self {
            frame: None,
            base: None,
            part: None,
            last_control: None,
            last_volume: None,
            last_brightness: None,
            last_keyboard: None,
            size: (0, 0),
            scale_bits: 0,
            gpu_mode: false,
            valid: false,
            frame_number: 0,
            history: Vec::new(),
        }
    }
}

impl FrameState {
    pub fn frame(&self) -> Option<&Pixmap> {
        self.frame.as_ref()
    }

    pub fn frame_number(&self) -> u64 {
        self.frame_number
    }

    pub fn damage_since(
        &self,
        frame: u64,
        width: u32,
        height: u32,
    ) -> Option<Vec<RectPx>> {
        if frame == 0 || frame >= self.frame_number {
            return if frame == self.frame_number && frame != 0 {
                Some(Vec::new())
            } else {
                None
            };
        }
        let oldest = self.history.first().map(|(frame, _)| *frame);
        if oldest.is_none_or(|oldest| frame.saturating_add(1) < oldest) {
            return None;
        }
        let mut rects = Vec::new();
        for (at, rect) in &self.history {
            if *at > frame {
                rects.push(*rect);
            }
        }
        Some(merge_rects(rects, width, height))
    }

    fn record_damage(&mut self, full: bool, damage: &[RectPx]) {
        self.frame_number = self.frame_number.wrapping_add(1).max(1);
        if full {
            self.history.clear();
        }
        for rect in damage {
            self.history.push((self.frame_number, *rect));
        }
        while self.history.len() > MAX_DAMAGE_HISTORY {
            let oldest = self.history[0].0;
            let end = self
                .history
                .iter()
                .position(|(frame, _)| *frame != oldest)
                .unwrap_or(self.history.len());
            self.history.drain(0..end);
        }
    }
}

pub(super) fn lock_background(theme: &Theme) -> Color {
    if theme.transparent {
        theme.bg
    } else {
        Color::rgba(0, 0, 0, 255)
    }
}

fn fade(color: Color, opacity: f32) -> Color {
    Color {
        a: (color.a as f32 * opacity.clamp(0.0, 1.0)).round().clamp(0.0, 255.0) as u8,
        ..color
    }
}

fn text_width(fonts: &Fonts, scale: f32, text: &str, size: f32) -> f32 {
    if fonts.text.is_none() {
        return 0.0;
    }
    let px = size * scale;
    let mut width = 0.0;
    for ch in text.chars() {
        if let Some(glyph) = fonts.glyph(false, ch, px) {
            width += glyph.advance;
        }
    }
    width / scale
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_layout(
    fonts: &Fonts,
    scale: f32,
    width: f32,
    height: f32,
    ui: &UiSession,
    username: &str,
    language: &str,
    battery: &BatteryState,
    now: Instant,
) -> LockLayout {
    let avatar_h = input::AVATAR_SIZE;
    let username_h = if username.is_empty() {
        0.0
    } else {
        draw::text_line_height(fonts, USERNAME_PX, scale)
    };
    let clock_h = draw::text_line_height(fonts, CLOCK_PX, scale);
    let password_h =
        draw::text_line_height(fonts, PASSWORD_PX, scale) + input::PASSWORD_PADDING_Y;
    let failure_h = if ui.failure() {
        draw::text_line_height(fonts, FAILURE_PX, scale)
    } else {
        0.0
    };
    let metrics = LayoutMetrics {
        avatar_h,
        username_h,
        clock_h,
        password_h,
        failure_h,
        height_progress: ui.height_progress(now),
    };
    let language_w = text_width(fonts, scale, language, 12.0);
    let battery_text = input::quick_battery_text(battery);
    let battery_text_w = battery_text
        .as_deref()
        .map(|text| text_width(fonts, scale, text, input::TOP_BATTERY_PX));
    LockLayout::compute(width, height, &metrics).with_top_controls(language_w, battery_text_w)
}

#[derive(Clone)]
struct AvatarCache {
    source: Rc<Pixmap>,
    scale_bits: u32,
    size_bits: u32,
    radius_bits: u32,
    pixmap: Rc<Pixmap>,
}

#[derive(Clone)]
pub(super) struct LockTextures {
    pub base: u64,
    pub control_revision: u64,
    pub volume_revision: u64,
    pub brightness_revision: u64,
    pub keyboard_revision: u64,
    avatar_revision: u64,
    avatar: Option<AvatarCache>,
}

impl LockTextures {
    pub(super) fn new(base: u64) -> Self {
        Self {
            base,
            control_revision: 0,
            volume_revision: 0,
            brightness_revision: 0,
            keyboard_revision: 0,
            avatar_revision: 0,
            avatar: None,
        }
    }

    fn key(&self, slot: u64, revision: u64) -> TextureKey {
        TextureKey {
            id: self.base + slot,
            revision: revision.max(1),
        }
    }
}

fn prepare_avatar_layer(
    textures: &mut LockTextures,
    source: Option<&Rc<Pixmap>>,
    scale: f32,
    radius: f32,
) -> Option<(Rc<Pixmap>, TextureKey)> {
    let source = source?;
    let scale_bits = scale.to_bits();
    let size_bits = input::AVATAR_SIZE.to_bits();
    let radius_bits = radius.to_bits();
    let cached = textures.avatar.as_ref().is_some_and(|cache| {
        Rc::ptr_eq(&cache.source, source)
            && cache.scale_bits == scale_bits
            && cache.size_bits == size_bits
            && cache.radius_bits == radius_bits
    });
    if !cached {
        let Some(pixmap) = draw::transform_pixmap(
            source,
            input::AVATAR_SIZE,
            input::AVATAR_SIZE,
            radius,
            0.0,
            true,
            scale,
        ) else {
            textures.avatar = None;
            return None;
        };
        let pixmap = Rc::new(pixmap);
        textures.avatar = Some(AvatarCache {
            source: Rc::clone(source),
            scale_bits,
            size_bits,
            radius_bits,
            pixmap: Rc::clone(&pixmap),
        });
        textures.avatar_revision = textures.avatar_revision.wrapping_add(1).max(1);
    }
    let avatar = textures.avatar.as_ref()?;
    let key = textures.key(AVATAR_LAYER_ID, textures.avatar_revision);
    Some((Rc::clone(&avatar.pixmap), key))
}

pub(super) enum LockRender {
    Cpu,
    Gpu(gpu::Scene),
}

pub(super) struct LockRenderResult {
    pub render: LockRender,
    pub full: bool,
}

pub(super) struct LockScene<'a> {
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    pub now: Instant,
    pub state: &'a DaemonState,
    pub battery: &'a BatteryState,
    pub ui: &'a UiSession,
    pub clock_text: &'a str,
    pub username: &'a str,
    pub avatar: Option<&'a Rc<Pixmap>>,
    pub logo: Option<&'a Rc<Pixmap>>,
    pub hover: Option<LockHit>,
    pub fonts: &'a Fonts,
    pub icons: &'a mut IconCache,
    pub background: &'a LockBackground,
    pub background_cache: &'a mut BackgroundCache,
    pub blur_cache: &'a mut Option<BlurCache>,
    pub control: &'a mut ControlCenter,
    pub control_cache: &'a mut Option<Rc<Pixmap>>,
    pub control_cache_valid: &'a mut bool,
    pub control_layout: &'a mut Option<ControlLayout>,
    pub power: &'a mut PowerMenu,
    pub volume_osd: &'a mut super::super::osd::VolumeOsd,
    pub volume_cache: &'a mut Option<Rc<Pixmap>>,
    pub brightness_osd: &'a mut super::super::osd::BrightnessOsd,
    pub brightness_cache: &'a mut Option<Rc<Pixmap>>,
    pub keyboard_osd: &'a mut super::super::osd::KeyboardBrightnessOsd,
    pub keyboard_cache: &'a mut Option<Rc<Pixmap>>,
    pub textures: &'a mut LockTextures,
}

fn copy_pixmap_rect(
    src: &Pixmap,
    src_rect: RectPx,
    dst: &mut Pixmap,
    dst_x: i32,
    dst_y: i32,
) {
    if src_rect.w <= 0 || src_rect.h <= 0 {
        return;
    }
    let sw = src.width() as i32;
    let sh = src.height() as i32;
    let dw = dst.width() as i32;
    let dh = dst.height() as i32;
    let src_data = src.data();
    let dst_data = dst.data_mut();
    let row_bytes = src_rect.w as usize * 4;
    for row in 0..src_rect.h {
        let sy = src_rect.y + row;
        let dy = dst_y + row;
        if sy < 0 || sy >= sh || dy < 0 || dy >= dh {
            continue;
        }
        let sx = src_rect.x;
        let dx = dst_x;
        if sx < 0 || dx < 0 || sx + src_rect.w > sw || dx + src_rect.w > dw {
            continue;
        }
        let src_start = (sy as usize * sw as usize + sx as usize) * 4;
        let dst_start = (dy as usize * dw as usize + dx as usize) * 4;
        dst_data[dst_start..dst_start + row_bytes]
            .copy_from_slice(&src_data[src_start..src_start + row_bytes]);
    }
}

fn control_pixel_rect(
    draw: Option<&(Rc<Pixmap>, input::Rect, f32)>,
    width: f32,
    height: f32,
    scale: f32,
    px_w: u32,
    px_h: u32,
) -> Option<RectPx> {
    let (pix, card, opacity) = draw?;
    if *opacity <= 0.0 || pix.width() == 0 || pix.height() == 0 {
        return None;
    }
    let s = scale.max(0.01);
    let clip_y = (input::TOP_CONTROLS_HEIGHT * s).round() as i32;
    let clip_bottom = (height * s).round() as i32;
    let placed = RectPx::new(
        (card.x * scale).round() as i32,
        (card.y * scale).round() as i32,
        pix.width() as i32,
        pix.height() as i32,
    );
    let clip = RectPx::new(
        0,
        clip_y,
        (width * s).round().max(1.0) as i32,
        (clip_bottom - clip_y).max(1),
    );
    placed.intersect(clip)?.clamped(px_w, px_h)
}

fn texture_pixel_rect(
    draw: Option<&(Rc<Pixmap>, f32, f32)>,
    scale: f32,
    px_w: u32,
    px_h: u32,
) -> Option<RectPx> {
    let (pix, x, y) = draw?;
    if pix.width() == 0 || pix.height() == 0 {
        return None;
    }
    RectPx::new(
        (x * scale).round() as i32,
        (y * scale).round() as i32,
        pix.width() as i32,
        pix.height() as i32,
    )
    .clamped(px_w, px_h)
}

#[allow(clippy::too_many_arguments)]
fn draw_overlays(
    painter: &mut Painter<'_>,
    layout: &LockLayout,
    width: f32,
    height: f32,
    scale: f32,
    state: &DaemonState,
    battery: &BatteryState,
    ui: &UiSession,
    fonts: &Fonts,
    now: Instant,
    clock_text: &str,
    username: &str,
    avatar_layer: Option<(Rc<Pixmap>, TextureKey)>,
    language: &str,
    opacity: f32,
    hover: Option<LockHit>,
    control_draw: Option<(&Rc<Pixmap>, input::Rect, f32, TextureKey)>,
    volume_draw: Option<(&Rc<Pixmap>, f32, f32, TextureKey)>,
    brightness_draw: Option<(&Rc<Pixmap>, f32, f32, TextureKey)>,
    keyboard_draw: Option<(&Rc<Pixmap>, f32, f32, TextureKey)>,
    power: &mut PowerMenu,
    dim: f32,
) {
    let theme = &state.theme;
    if !state.lock_blur_enabled && opacity > 0.01 {
        let base = theme
            .surface_container
            .with_alpha(theme.surface_alpha());
        painter.fill_rrect(
            layout.card.x,
            layout.card.y,
            layout.card.w,
            layout.card.h,
            theme.shape_extra_large(),
            fade(base, opacity),
        );
    }
    draw_top_section(
        painter,
        layout,
        width,
        scale,
        theme,
        fonts,
        opacity,
        username,
        avatar_layer,
    );
    let clock_mid = layout.clock.y + layout.clock.h / 2.0;
    let clock = clock_text.get(0..5).unwrap_or(clock_text);
    painter.draw_text_centered(clock, width / 2.0, clock_mid, CLOCK_PX, theme.on_surface);
    draw_bottom_section(
        painter,
        layout,
        width,
        scale,
        theme,
        fonts,
        ui,
        opacity,
        now,
        hover,
    );
    draw_top_controls(
        painter,
        layout,
        state,
        battery,
        language,
        opacity,
        hover == Some(LockHit::Quick) && !ui.menu_open(),
    );
    if power.visible() && ui.content_shown() {
        power::draw_power_menu(painter, power, width, now, theme);
    }
    if let Some((pix, x, y, key)) = volume_draw {
        painter.draw_texture_at_opacity(pix, key, x, y, 1.0);
    }
    if let Some((pix, x, y, key)) = brightness_draw {
        painter.draw_texture_at_opacity(pix, key, x, y, 1.0);
    }
    if let Some((pix, x, y, key)) = keyboard_draw {
        painter.draw_texture_at_opacity(pix, key, x, y, 1.0);
    }
    if let Some((pix, card, control_opacity, key)) = control_draw {
        if control_opacity > 0.0 {
            let s = scale.max(0.01);
            let clip_y = (input::TOP_CONTROLS_HEIGHT * s).round();
            let clip_bottom = (height * s).round();
            let clip_h = (clip_bottom - clip_y).max(1.0);
            painter.set_clip_rounded(
                0.0,
                clip_y,
                (width * s).round().max(1.0),
                clip_h,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
            );
            painter.draw_texture_at_opacity(pix, key, card.x, card.y, control_opacity);
            painter.clear_clip();
        }
    }
    if dim > 0.0 {
        painter.fill_rect(
            0.0,
            0.0,
            width,
            height,
            Color::rgba(0, 0, 0, (dim * 255.0).round().clamp(0.0, 255.0) as u8),
        );
    }
}

pub(super) fn render_lock_scene(
    scene: LockScene<'_>,
    frame_state: &mut FrameState,
    px_w: u32,
    px_h: u32,
    want_gpu: bool,
    mode: RedrawMode,
) -> LockRenderResult {
    let mut gpu_scene = if want_gpu {
        gpu::new_scene_for(px_w, px_h)
    } else {
        None
    };
    let use_gpu = gpu_scene.is_some();
    let LockScene {
        width,
        height,
        scale,
        now,
        state,
        battery,
        ui,
        clock_text,
        username,
        avatar,
        logo,
        hover,
        fonts,
        icons,
        background,
        background_cache,
        blur_cache,
        control,
        control_cache,
        control_cache_valid,
        control_layout,
        power,
        volume_osd,
        volume_cache,
        brightness_osd,
        brightness_cache,
        keyboard_osd,
        keyboard_cache,
        textures,
    } = scene;
    let texture_base = textures.base;
    let theme = &state.theme;
    let control_visible = ui.menu_visible(now);
    let control_redraw_due = control.connecting_redraw_needed(state, now);
    let control_draw = if control_visible {
        let offset = ui.menu_offset(now);
        let use_cache = *control_cache_valid
            && !control.animating(now)
            && !control_redraw_due
            && control_cache.is_some()
            && control_layout.is_some();
        let (pix, layout) = if use_cache {
            (
                control_cache.take().unwrap(),
                control_layout.clone().unwrap(),
            )
        } else {
            let reuse = take_cached_pixmap(control_cache);
            let (pix, layout) = draw_control_center_with_max_height(
                state,
                control,
                theme,
                fonts,
                icons,
                height,
                scale,
                Some(input::LOCK_CARD_MAX_HEIGHT),
                now,
                reuse,
            );
            let animating =
                control.animating(now) || control.connecting_redraw_needed(state, now);
            *control_cache_valid = !animating;
            *control_layout = Some(layout.clone());
            textures.control_revision = textures.control_revision.wrapping_add(1).max(1);
            (Rc::new(pix), layout)
        };
        let card = input::control_card_rect(width, scale, layout.card_width, layout.card_height, offset);
        let opacity = if theme.transparent {
            1.0
        } else {
            (1.0 - offset).clamp(0.0, 1.0)
        };
        Some((pix, card, opacity))
    } else {
        *control_layout = None;
        *control_cache_valid = false;
        control_cache.take();
        None
    };
    let osd_h = OSD_CARD_H + 64.0;
    let volume_draw = if volume_osd.visible(now) {
        let reuse = take_cached_pixmap(volume_cache);
        let pix = draw_volume_surface(
            &state.audio,
            volume_osd,
            fonts,
            icons,
            theme,
            OSD_CARD_W,
            osd_h,
            scale,
            now,
            reuse,
        );
        textures.volume_revision = textures.volume_revision.wrapping_add(1).max(1);
        let x = (width - OSD_CARD_W) / 2.0;
        let y = height - osd_h;
        Some((Rc::new(pix), x, y))
    } else {
        volume_cache.take();
        None
    };
    let brightness_draw = if brightness_osd.visible(now) {
        let reuse = take_cached_pixmap(brightness_cache);
        let pix = draw_brightness_surface(
            state.brightness,
            brightness_osd,
            fonts,
            icons,
            theme,
            OSD_CARD_W,
            osd_h,
            scale,
            now,
            reuse,
        );
        textures.brightness_revision =
            textures.brightness_revision.wrapping_add(1).max(1);
        let x = (width - OSD_CARD_W) / 2.0;
        let y = height - osd_h;
        Some((Rc::new(pix), x, y))
    } else {
        brightness_cache.take();
        None
    };
    let keyboard_draw = if keyboard_osd.visible(now) {
        let reuse = take_cached_pixmap(keyboard_cache);
        let pix = draw_keyboard_brightness_surface(
            state.keyboard_brightness,
            keyboard_osd,
            fonts,
            icons,
            theme,
            OSD_CARD_W,
            osd_h,
            scale,
            now,
            reuse,
        );
        textures.keyboard_revision = textures.keyboard_revision.wrapping_add(1).max(1);
        let x = (width - OSD_CARD_W) / 2.0;
        let y = height - osd_h;
        Some((Rc::new(pix), x, y))
    } else {
        keyboard_cache.take();
        None
    };
    let control_rect = control_pixel_rect(control_draw.as_ref(), width, height, scale, px_w, px_h);
    let volume_rect = texture_pixel_rect(volume_draw.as_ref(), scale, px_w, px_h);
    let brightness_rect = texture_pixel_rect(brightness_draw.as_ref(), scale, px_w, px_h);
    let keyboard_rect = texture_pixel_rect(keyboard_draw.as_ref(), scale, px_w, px_h);
    let size_changed =
        frame_state.size != (px_w, px_h) || frame_state.scale_bits != scale.to_bits();
    let missing_cpu = !use_gpu
        && (frame_state.frame.is_none()
            || frame_state.base.is_none()
            || frame_state
                .frame
                .as_ref()
                .is_some_and(|pixmap| pixmap.width() != px_w || pixmap.height() != px_h)
            || frame_state
                .base
                .as_ref()
                .is_some_and(|pixmap| pixmap.width() != px_w || pixmap.height() != px_h));
    let full = mode == RedrawMode::Full
        || !frame_state.valid
        || size_changed
        || frame_state.gpu_mode != use_gpu
        || missing_cpu;
    let damage = if full {
        vec![full_rect(px_w, px_h)]
    } else {
        let mut dirty = Vec::new();
        for rect in [
            frame_state.last_control,
            control_rect,
            frame_state.last_volume,
            volume_rect,
            frame_state.last_brightness,
            brightness_rect,
            frame_state.last_keyboard,
            keyboard_rect,
        ]
        .into_iter()
        .flatten()
        {
            dirty.push(rect.expand(1));
        }
        merge_rects(dirty, px_w, px_h)
    };
    let content_shown = ui.content_shown();
    let language = state.language_label();
    let layout = build_layout(
        fonts,
        scale,
        width,
        height,
        ui,
        username,
        &language,
        battery,
        now,
    );
    let opacity = ui.opacity_progress(now);
    let avatar_layer = if opacity > 0.01 {
        prepare_avatar_layer(
            textures,
            avatar.or(logo),
            scale,
            theme.shape_full(),
        )
    } else {
        None
    };
    let dim = ui.dim_opacity(now);
    let control_key = textures.key(CONTROL_LAYER_ID, textures.control_revision);
    let volume_key = textures.key(VOLUME_LAYER_ID, textures.volume_revision);
    let brightness_key = textures.key(BRIGHTNESS_LAYER_ID, textures.brightness_revision);
    let keyboard_key = textures.key(KEYBOARD_LAYER_ID, textures.keyboard_revision);

    let render = if use_gpu {
        let mut scene = gpu_scene.take().unwrap_or_else(gpu::Scene::new);
        background.draw_cached_scene(
            &mut scene,
            background_cache,
            blur_cache,
            state,
            content_shown,
            now,
            width,
            height,
            px_w,
            px_h,
            scale,
            fonts,
            icons,
            texture_base,
        );
        let mut painter = Painter::from_scene(scene, px_w, px_h, scale, fonts, icons);
        draw_overlays(
            &mut painter,
            &layout,
            width,
            height,
            scale,
            state,
            battery,
            ui,
            fonts,
            now,
            clock_text,
            username,
            avatar_layer,
            &language,
            opacity,
            hover,
            control_draw
                .as_ref()
                .map(|(pix, card, opacity)| (pix, *card, *opacity, control_key)),
            volume_draw
                .as_ref()
                .map(|(pix, x, y)| (pix, *x, *y, volume_key)),
            brightness_draw
                .as_ref()
                .map(|(pix, x, y)| (pix, *x, *y, brightness_key)),
            keyboard_draw
                .as_ref()
                .map(|(pix, x, y)| (pix, *x, *y, keyboard_key)),
            power,
            dim,
        );
        LockRender::Gpu(painter.into_scene().unwrap_or_else(gpu::Scene::new))
    } else {
        let mut frame = frame_state.frame.take().unwrap_or_else(|| {
            Pixmap::new(px_w, px_h).unwrap_or_else(|| Pixmap::new(1, 1).unwrap())
        });
        if frame.width() != px_w || frame.height() != px_h {
            frame = Pixmap::new(px_w, px_h).unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
        }
        if full {
            let mut base = match frame_state.base.take() {
                Some(pixmap) if pixmap.width() == px_w && pixmap.height() == px_h => pixmap,
                _ => Pixmap::new(px_w, px_h).unwrap_or_else(|| Pixmap::new(1, 1).unwrap()),
            };
            base.fill(tiny_skia::Color::TRANSPARENT);
            background.draw_cached(
                &mut base,
                background_cache,
                blur_cache,
                state,
                content_shown,
                now,
                width,
                height,
                px_w,
                px_h,
                scale,
                fonts,
                icons,
            );
            frame.data_mut().copy_from_slice(base.data());
            let mut painter = Painter::new_on_existing(frame, scale, fonts, icons);
            draw_overlays(
                &mut painter,
                &layout,
                width,
                height,
                scale,
                state,
                battery,
                ui,
                fonts,
                now,
                clock_text,
                username,
                avatar_layer,
                &language,
                opacity,
                hover,
                control_draw
                    .as_ref()
                    .map(|(pix, card, opacity)| (pix, *card, *opacity, control_key)),
                volume_draw
                    .as_ref()
                    .map(|(pix, x, y)| (pix, *x, *y, volume_key)),
                brightness_draw
                    .as_ref()
                    .map(|(pix, x, y)| (pix, *x, *y, brightness_key)),
                keyboard_draw
                    .as_ref()
                    .map(|(pix, x, y)| (pix, *x, *y, keyboard_key)),
                power,
                dim,
            );
            frame = painter.into_pixmap();
            frame_state.base = Some(base);
        } else {
            let base = frame_state
                .base
                .take()
                .unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
            for rect in &damage {
                let mut part = match frame_state.part.take() {
                    Some(pixmap)
                        if pixmap.width() == rect.w as u32 && pixmap.height() == rect.h as u32 =>
                    {
                        pixmap
                    }
                    _ => Pixmap::new(rect.w as u32, rect.h as u32)
                        .unwrap_or_else(|| Pixmap::new(1, 1).unwrap()),
                };
                copy_pixmap_rect(
                    &base,
                    *rect,
                    &mut part,
                    0,
                    0,
                );
                let mut painter = Painter::new_on_existing(part, scale, fonts, icons);
                painter.set_offset_px(-(rect.x as f32), -(rect.y as f32));
                draw_overlays(
                    &mut painter,
                    &layout,
                    width,
                    height,
                    scale,
                    state,
                    battery,
                    ui,
                    fonts,
                    now,
                    clock_text,
                    username,
                    avatar_layer.clone(),
                    &language,
                    opacity,
                    hover,
                    control_draw
                        .as_ref()
                        .map(|(pix, card, opacity)| (pix, *card, *opacity, control_key)),
                    volume_draw
                        .as_ref()
                        .map(|(pix, x, y)| (pix, *x, *y, volume_key)),
                    brightness_draw
                        .as_ref()
                        .map(|(pix, x, y)| (pix, *x, *y, brightness_key)),
                    keyboard_draw
                        .as_ref()
                        .map(|(pix, x, y)| (pix, *x, *y, keyboard_key)),
                    power,
                    dim,
                );
                let part = painter.into_pixmap();
                copy_pixmap_rect(
                    &part,
                    RectPx::new(0, 0, rect.w, rect.h),
                    &mut frame,
                    rect.x,
                    rect.y,
                );
                frame_state.part = Some(part);
            }
            frame_state.base = Some(base);
        }
        frame_state.frame = Some(frame);
        LockRender::Cpu
    };
    if let Some((pix, _, _)) = control_draw {
        *control_cache = Some(pix);
    }
    if let Some((pix, _, _)) = volume_draw {
        *volume_cache = Some(pix);
    }
    if let Some((pix, _, _)) = brightness_draw {
        *brightness_cache = Some(pix);
    }
    if let Some((pix, _, _)) = keyboard_draw {
        *keyboard_cache = Some(pix);
    }
    if use_gpu {
        frame_state.frame = None;
        frame_state.base = None;
        frame_state.part = None;
    }
    frame_state.last_control = control_rect;
    frame_state.last_volume = volume_rect;
    frame_state.last_brightness = brightness_rect;
    frame_state.last_keyboard = keyboard_rect;
    frame_state.size = (px_w, px_h);
    frame_state.scale_bits = scale.to_bits();
    frame_state.gpu_mode = use_gpu;
    frame_state.valid = true;
    frame_state.record_damage(full, &damage);
    LockRenderResult { render, full }
}

fn take_cached_pixmap(cache: &mut Option<Rc<Pixmap>>) -> Option<Pixmap> {
    let pixmap = cache.take()?;
    match Rc::try_unwrap(pixmap) {
        Ok(pixmap) => Some(pixmap),
        Err(shared) => Some((*shared).clone()),
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_top_controls(
    painter: &mut Painter<'_>,
    layout: &LockLayout,
    state: &DaemonState,
    battery: &BatteryState,
    language: &str,
    opacity: f32,
    qs_hover: bool,
) {
    if opacity <= 0.01 {
        return;
    }
    let theme = &state.theme;
    let cat = |c: Color| fade(c, opacity);
    let lang = layout.language;
    if lang.w > 0.0 && lang.h > 0.0 {
        painter.draw_text_centered(
            language,
            lang.x + lang.w / 2.0,
            lang.y + lang.h / 2.0,
            12.0,
            cat(theme.fg),
        );
    }
    let quick = layout.quick;
    if quick.w <= 0.0 || quick.h <= 0.0 {
        return;
    }
    if qs_hover {
        painter.fill_rrect(
            quick.x,
            quick.y,
            quick.w,
            quick.h,
            theme.shape_full(),
            cat(theme.fg),
        );
    }
    let battery_text = input::quick_battery_text(battery);
    let battery_text_w = battery_text
        .as_deref()
        .map(|text| painter.text_width(text, input::TOP_BATTERY_PX));
    let row_w = input::top_quick_row_width(battery_text_w);
    let row_x = quick.x + (quick.w - row_w) / 2.0;
    let cy = quick.y + quick.h / 2.0;
    let audio_color = if qs_hover { theme.bg } else { theme.fg };
    painter.draw_material_icon(
        input::quick_audio_icon(&state.audio),
        row_x + input::TOP_ICON_SIZE / 2.0,
        cy,
        input::TOP_ICON_SIZE,
        cat(audio_color),
    );
    let net_x = row_x + input::TOP_ICON_SIZE + input::TOP_ROW_SPACING;
    let net_color = if qs_hover {
        theme.bg
    } else if state.network_online() {
        theme.fg
    } else {
        theme.muted2
    };
    painter.draw_material_icon(
        input::quick_network_icon(state),
        net_x + input::TOP_ICON_SIZE / 2.0,
        cy,
        input::TOP_ICON_SIZE,
        cat(net_color),
    );
    if let Some(bat_name) = input::quick_battery_icon(battery) {
        let bat_x = net_x + input::TOP_ICON_SIZE + input::TOP_ROW_SPACING;
        painter.draw_material_icon(
            &bat_name,
            bat_x + input::TOP_ICON_SIZE / 2.0,
            cy,
            input::TOP_ICON_SIZE,
            cat(audio_color),
        );
        if let Some(text) = battery_text.as_deref() {
            painter.draw_text_left(
                text,
                bat_x + input::TOP_ICON_SIZE + input::TOP_BATTERY_GAP,
                cy,
                input::TOP_BATTERY_PX,
                cat(audio_color),
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_top_section(
    painter: &mut Painter<'_>,
    layout: &LockLayout,
    width: f32,
    scale: f32,
    theme: &Theme,
    fonts: &Fonts,
    opacity: f32,
    username: &str,
    avatar: Option<(Rc<Pixmap>, TextureKey)>,
) {
    let top = layout.top_section;
    if top.h <= 0.0 || opacity <= 0.01 {
        return;
    }
    let s = scale.max(0.01);
    let clip_x0 = (top.x * s).round();
    let clip_y0 = (top.y * s).round();
    let clip_x1 = ((top.x + top.w) * s).round();
    let clip_y1 = ((top.y + top.h) * s).round();
    painter.set_clip_rounded(
        clip_x0,
        clip_y0,
        (clip_x1 - clip_x0).max(1.0),
        (clip_y1 - clip_y0).max(1.0),
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
    );
    let mut y = top.y;
    let ax = (width - input::AVATAR_SIZE) / 2.0;
    let radius = theme.shape_full();
    painter.fill_rrect(
        ax,
        y,
        input::AVATAR_SIZE,
        input::AVATAR_SIZE,
        radius,
        fade(theme.surface_container_highest, opacity),
    );
    if let Some((pixmap, key)) = avatar {
        painter.draw_texture_at_opacity(&pixmap, key, ax, y, opacity);
    }
    y += input::AVATAR_SIZE;
    if !username.is_empty() {
        y += input::CONTENT_SPACING;
        let user_h = draw::text_line_height(fonts, USERNAME_PX, scale);
        let text = if painter.text_width(username, USERNAME_PX) > input::CONTENT_WIDTH {
            painter.truncate_elided(username, USERNAME_PX, input::CONTENT_WIDTH)
        } else {
            username.to_string()
        };
        painter.draw_text_centered(
            &text,
            width / 2.0,
            y + user_h / 2.0,
            USERNAME_PX,
            fade(theme.on_surface_variant, opacity),
        );
    }
    painter.clear_clip();
}

#[allow(clippy::too_many_arguments)]
fn draw_bottom_section(
    painter: &mut Painter<'_>,
    layout: &LockLayout,
    width: f32,
    scale: f32,
    theme: &Theme,
    fonts: &Fonts,
    ui: &UiSession,
    opacity: f32,
    now: Instant,
    hover: Option<LockHit>,
) {
    let bottom = layout.bottom_section;
    if bottom.h <= 0.0 || opacity <= 0.01 {
        return;
    }
    let s = scale.max(0.01);
    let clip_x0 = (bottom.x * s).round();
    let clip_y0 = (bottom.y * s).round();
    let clip_x1 = ((bottom.x + bottom.w) * s).round();
    let clip_y1 = ((bottom.y + bottom.h) * s).round();
    painter.set_clip_rounded(
        clip_x0,
        clip_y0,
        (clip_x1 - clip_x0).max(1.0),
        (clip_y1 - clip_y0).max(1.0),
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
    );
    let field = layout.password_full;
    let focused = ui.content_shown() && !ui.auth_in_progress();
    let border_color = if ui.failure() {
        fade(theme.error, opacity)
    } else if focused {
        fade(theme.primary, opacity)
    } else {
        fade(theme.outline_role, opacity)
    };
    let border_width = if focused { 2.0 } else { 1.0 };
    painter.fill_rrect(
        field.x,
        field.y,
        field.w,
        field.h,
        theme.shape_small(),
        fade(theme.surface_container_highest, opacity),
    );
    painter.stroke_rrect(
        field.x,
        field.y,
        field.w,
        field.h,
        theme.shape_small(),
        border_width,
        border_color,
    );
    let chars = ui.password_chars();
    let glyphs = ui.password_glyphs(now);
    if chars > 0 || !glyphs.is_empty() {
        let text_x = field.x + input::PASSWORD_TEXT_PADDING_X;
        let text_limit = layout.password_toggle.x - input::PASSWORD_TOGGLE_GAP;
        let text_cy = field.y + field.h / 2.0;
        let line_h = draw::text_line_height(fonts, PASSWORD_PX, scale);
        let char_len = painter.text_width("0", PASSWORD_PX).max(1.0);
        let text_color = fade(theme.on_surface, opacity);
        let mut cursor = text_x;
        for glyph in &glyphs {
            let width_factor = glyph.width.clamp(0.0, 1.0);
            let cell_w = char_len * width_factor;
            let slot_w = (char_len + PASSWORD_CELL_PADDING) * width_factor;
            if cursor >= text_limit || slot_w <= 0.001 {
                cursor += slot_w;
                continue;
            }
            if cursor + cell_w > text_limit {
                break;
            }
            let cx = cursor + cell_w / 2.0;
            if glyph.text > 0.001 {
                let size = PASSWORD_PX * glyph.text;
                let dy = line_h * 0.8 * glyph.translate_y;
                let mut buf = [0u8; 4];
                let text = glyph.ch.encode_utf8(&mut buf);
                painter.draw_text_centered(
                    text,
                    cx,
                    text_cy + dy,
                    size,
                    text_color,
                );
            }
            if glyph.dot > 0.001 {
                let r = PASSWORD_DOT_DIAMETER / 2.0 * glyph.dot;
                painter.fill_rrect(
                    cx - r,
                    text_cy - r,
                    r * 2.0,
                    r * 2.0,
                    r,
                    text_color,
                );
            }
            cursor += slot_w;
        }
    }
    let toggle = layout.password_toggle;
    if toggle.w > 0.0 && toggle.h > 0.0 {
        let toggle_hover = hover == Some(LockHit::PasswordToggle);
        if toggle_hover {
            painter.fill_rrect(
                toggle.x,
                toggle.y,
                toggle.w,
                toggle.h,
                theme.shape_full(),
                fade(theme.on_surface_variant, opacity * 0.14),
            );
        }
        let icon = if ui.show_password() {
            "visibility_off"
        } else {
            "visibility"
        };
        let icon_color = if ui.show_password() {
            theme.primary
        } else if toggle_hover {
            theme.on_surface
        } else {
            theme.on_surface_variant
        };
        painter.draw_material_icon(
            icon,
            toggle.x + toggle.w / 2.0,
            toggle.y + toggle.h / 2.0,
            PASSWORD_TOGGLE_ICON_PX,
            fade(icon_color, opacity),
        );
    }
    if ui.failure() && layout.failure.h > 0.0 {
        let failure_h = draw::text_line_height(fonts, FAILURE_PX, scale);
        painter.draw_text_centered(
            FAILURE_TEXT,
            width / 2.0,
            layout.failure.y + failure_h / 2.0,
            FAILURE_PX,
            fade(theme.error, opacity),
        );
    }
    painter.clear_clip();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rects_merge_overlaps_and_clip_to_surface() {
        let merged = merge_rects(
            vec![
                RectPx::new(-4, -4, 12, 12),
                RectPx::new(6, 6, 10, 10),
                RectPx::new(90, 90, 30, 30),
            ],
            100,
            100,
        );
        assert_eq!(
            merged,
            vec![RectPx::new(0, 0, 16, 16), RectPx::new(90, 90, 10, 10)]
        );
    }

    #[test]
    fn rects_drop_empty_intersections() {
        assert!(RectPx::new(0, 0, 5, 5)
            .intersect(RectPx::new(5, 0, 5, 5))
            .is_none());
        assert!(merge_rects(vec![RectPx::new(100, 100, 5, 5)], 100, 100).is_empty());
    }

    #[test]
    fn damage_history_reports_union_since_slot_frame() {
        let mut state = FrameState::default();
        state.record_damage(true, &[full_rect(100, 100)]);
        assert_eq!(state.frame_number(), 1);
        assert_eq!(state.damage_since(0, 100, 100), None);
        state.record_damage(false, &[RectPx::new(10, 10, 5, 5)]);
        state.record_damage(false, &[RectPx::new(20, 20, 5, 5)]);
        assert_eq!(
            state.damage_since(1, 100, 100),
            Some(vec![
                RectPx::new(10, 10, 5, 5),
                RectPx::new(20, 20, 5, 5)
            ])
        );
        assert_eq!(
            state.damage_since(2, 100, 100),
            Some(vec![RectPx::new(20, 20, 5, 5)])
        );
        assert_eq!(state.damage_since(3, 100, 100), Some(Vec::new()));
        assert_eq!(state.damage_since(4, 100, 100), None);
    }

    #[test]
    fn full_damage_discards_older_history_and_forces_full_for_stale_slots() {
        let mut state = FrameState::default();
        state.record_damage(true, &[full_rect(50, 50)]);
        let first = state.frame_number();
        state.record_damage(false, &[RectPx::new(1, 1, 2, 2)]);
        let second = state.frame_number();
        state.record_damage(true, &[full_rect(50, 50)]);
        assert_eq!(state.damage_since(first, 50, 50), None);
        assert_eq!(
            state.damage_since(second, 50, 50),
            Some(vec![full_rect(50, 50)])
        );
    }

    #[test]
    fn damage_history_trims_whole_frames_and_detects_gaps() {
        let mut state = FrameState::default();
        state.record_damage(true, &[full_rect(100, 100)]);
        for index in 0..40 {
            state.record_damage(false, &[RectPx::new(index, 0, 1, 1)]);
        }
        assert_eq!(state.frame_number(), 41);
        assert_eq!(state.damage_since(8, 100, 100), None);
        let retained = state.damage_since(9, 100, 100).unwrap();
        assert_eq!(retained.len(), MAX_DAMAGE_HISTORY);
        assert_eq!(
            state.damage_since(40, 100, 100),
            Some(vec![RectPx::new(39, 0, 1, 1)])
        );
    }

    #[test]
    fn copy_pixmap_rect_copies_only_selected_region() {
        let mut src = Pixmap::new(4, 4).unwrap();
        for (index, byte) in src.data_mut().iter_mut().enumerate() {
            *byte = (index % 251) as u8;
        }
        let mut dst = Pixmap::new(4, 4).unwrap();
        dst.fill(tiny_skia::Color::TRANSPARENT);
        copy_pixmap_rect(&src, RectPx::new(1, 1, 2, 1), &mut dst, 2, 0);
        let src_data = src.data();
        let dst_data = dst.data();
        for x in 0..4usize {
            let dst_start = x * 4;
            if (2..4).contains(&x) {
                let sx = x - 1;
                let src_start = (4 + sx) * 4;
                assert_eq!(
                    &dst_data[dst_start..dst_start + 4],
                    &src_data[src_start..src_start + 4]
                );
            } else {
                assert_eq!(&dst_data[dst_start..dst_start + 4], &[0, 0, 0, 0]);
            }
        }
        assert_eq!(&dst_data[16..], vec![0u8; 48].as_slice());
    }
}
