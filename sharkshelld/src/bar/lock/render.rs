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
const FAILURE_PX: f32 = 12.0;
const BULLET: &str = "•";
const FAILURE_TEXT: &str = "This Password is Incorrect";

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
    Cpu(Pixmap),
    Gpu(gpu::Scene),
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

pub(super) fn render_lock_scene(
    scene: LockScene<'_>,
    scratch: &mut Option<Pixmap>,
    px_w: u32,
    px_h: u32,
    want_gpu: bool,
) -> LockRender {
    let mut gpu_scene = if want_gpu {
        gpu::new_scene_for(px_w, px_h)
    } else {
        None
    };
    let use_gpu = gpu_scene.is_some();
    let mut cpu_pixmap = if use_gpu {
        None
    } else {
        Some(match scratch.take() {
            Some(pixmap) if pixmap.width() == px_w && pixmap.height() == px_h => pixmap,
            _ => Pixmap::new(px_w, px_h).unwrap_or_else(|| Pixmap::new(1, 1).unwrap()),
        })
    };
    if let Some(pixmap) = cpu_pixmap.as_mut() {
        pixmap.fill(tiny_skia::Color::TRANSPARENT);
    }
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
    let control_draw = if ui.menu_visible(now) {
        let offset = ui.menu_offset(now);
        let use_cache = *control_cache_valid
            && !control.animating(now)
            && !control.connecting_animating(state)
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
                control.animating(now) || control.connecting_animating(state);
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
    let content_shown = ui.content_shown();
    if let Some(scene) = gpu_scene.as_mut() {
        background.draw_cached_scene(
            scene,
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
    } else if let Some(pixmap) = cpu_pixmap.as_mut() {
        background.draw_cached(
            pixmap,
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
    }
    let mut painter = if use_gpu {
        Painter::from_scene(
            gpu_scene.take().unwrap_or_else(gpu::Scene::new),
            px_w,
            px_h,
            scale,
            fonts,
            icons,
        )
    } else {
        let pixmap = cpu_pixmap
            .take()
            .unwrap_or_else(|| Pixmap::new(px_w, px_h).unwrap_or_else(|| Pixmap::new(1, 1).unwrap()));
        Painter::new_on_existing(pixmap, scale, fonts, icons)
    };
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
    draw_top_section(
        &mut painter,
        &layout,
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
        &mut painter,
        &layout,
        width,
        scale,
        theme,
        fonts,
        ui,
        opacity,
    );
    draw_top_controls(
        &mut painter,
        &layout,
        state,
        battery,
        &language,
        opacity,
        hover == Some(LockHit::Quick) && !ui.menu_open(),
    );
    if power.visible() && ui.content_shown() {
        power::draw_power_menu(&mut painter, power, width, now, theme);
    }
    if let Some((pix, x, y)) = volume_draw {
        let key = textures.key(VOLUME_LAYER_ID, textures.volume_revision);
        painter.draw_texture_at_opacity(&pix, key, x, y, 1.0);
        *volume_cache = Some(pix);
    }
    if let Some((pix, x, y)) = brightness_draw {
        let key = textures.key(BRIGHTNESS_LAYER_ID, textures.brightness_revision);
        painter.draw_texture_at_opacity(&pix, key, x, y, 1.0);
        *brightness_cache = Some(pix);
    }
    if let Some((pix, x, y)) = keyboard_draw {
        let key = textures.key(KEYBOARD_LAYER_ID, textures.keyboard_revision);
        painter.draw_texture_at_opacity(&pix, key, x, y, 1.0);
        *keyboard_cache = Some(pix);
    }
    if let Some((pix, card, opacity)) = control_draw {
        if opacity > 0.0 {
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
            let key = textures.key(CONTROL_LAYER_ID, textures.control_revision);
            painter.draw_texture_at_opacity(&pix, key, card.x, card.y, opacity);
            painter.clear_clip();
        }
        *control_cache = Some(pix);
    }
    let dim = ui.dim_opacity(now);
    if dim > 0.0 {
        painter.fill_rect(
            0.0,
            0.0,
            width,
            height,
            Color::rgba(0, 0, 0, (dim * 255.0).round().clamp(0.0, 255.0) as u8),
        );
    }
    if use_gpu {
        LockRender::Gpu(painter.into_scene().unwrap_or_else(gpu::Scene::new))
    } else {
        LockRender::Cpu(painter.into_pixmap())
    }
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
    if chars > 0 {
        let bullet_w = painter.text_width(BULLET, PASSWORD_PX).max(1.0);
        let inner_w = (field.w - 20.0).max(1.0);
        let max_chars = (inner_w / bullet_w).floor().max(1.0) as usize;
        let shown = chars.min(max_chars);
        let text = BULLET.repeat(shown);
        painter.draw_text_left(
            &text,
            field.x + 10.0,
            field.y + field.h / 2.0,
            PASSWORD_PX,
            fade(theme.on_surface, opacity),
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
