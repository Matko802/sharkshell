use std::rc::Rc;
use std::time::Instant;

use tiny_skia::Pixmap;

use super::background::{self, BlurCache, LockBackground};
use super::input::{self, LayoutMetrics, LockHit, LockLayout};
use super::power::{self, PowerMenu};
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
    avatar_present: bool,
    username: &str,
    language: &str,
    battery_present: bool,
    now: Instant,
) -> LockLayout {
    let avatar_h = if avatar_present {
        input::AVATAR_SIZE
    } else {
        0.0
    };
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
    LockLayout::compute(width, height, &metrics).with_top_controls(language_w, battery_present)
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
    pub avatar: Option<&'a Pixmap>,
    pub hover: Option<LockHit>,
    pub fonts: &'a Fonts,
    pub icons: &'a mut IconCache,
    pub background: &'a LockBackground,
    pub blur_cache: &'a mut Option<BlurCache>,
    pub control: &'a mut ControlCenter,
    pub control_cache: &'a mut Option<Pixmap>,
    pub control_layout: &'a mut Option<ControlLayout>,
    pub power: &'a mut PowerMenu,
    pub volume_osd: &'a mut super::super::osd::VolumeOsd,
    pub volume_cache: &'a mut Option<Pixmap>,
    pub brightness_osd: &'a mut super::super::osd::BrightnessOsd,
    pub brightness_cache: &'a mut Option<Pixmap>,
    pub keyboard_osd: &'a mut super::super::osd::KeyboardBrightnessOsd,
    pub keyboard_cache: &'a mut Option<Pixmap>,
}

pub(super) fn draw_lock_scene(
    scene: LockScene<'_>,
    scratch: Option<Pixmap>,
    px_w: u32,
    px_h: u32,
) -> Pixmap {
    let mut pixmap = match scratch {
        Some(pixmap) if pixmap.width() == px_w && pixmap.height() == px_h => pixmap,
        _ => Pixmap::new(px_w, px_h).unwrap_or_else(|| Pixmap::new(1, 1).unwrap()),
    };
    pixmap.fill(tiny_skia::Color::TRANSPARENT);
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
        hover,
        fonts,
        icons,
        background,
        blur_cache,
        control,
        control_cache,
        control_layout,
        power,
        volume_osd,
        volume_cache,
        brightness_osd,
        brightness_cache,
        keyboard_osd,
        keyboard_cache,
    } = scene;
    let theme = &state.theme;
    let control_draw = if ui.menu_visible(now) {
        let offset = ui.menu_offset(now);
        let reuse = control_cache.take();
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
        let card = input::control_card_rect(width, scale, layout.card_width, layout.card_height, offset);
        let opacity = if theme.transparent {
            1.0
        } else {
            (1.0 - offset).clamp(0.0, 1.0)
        };
        *control_layout = Some(layout);
        Some((pix, card, opacity))
    } else {
        *control_layout = None;
        control_cache.take();
        None
    };
    let osd_h = OSD_CARD_H + 64.0;
    let volume_draw = if volume_osd.visible(now) {
        let reuse = volume_cache.take();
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
        let x = (width - OSD_CARD_W) / 2.0;
        let y = height - osd_h;
        Some((pix, x, y))
    } else {
        volume_cache.take();
        None
    };
    let brightness_draw = if brightness_osd.visible(now) {
        let reuse = brightness_cache.take();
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
        let x = (width - OSD_CARD_W) / 2.0;
        let y = height - osd_h;
        Some((pix, x, y))
    } else {
        brightness_cache.take();
        None
    };
    let keyboard_draw = if keyboard_osd.visible(now) {
        let reuse = keyboard_cache.take();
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
        let x = (width - OSD_CARD_W) / 2.0;
        let y = height - osd_h;
        Some((pix, x, y))
    } else {
        keyboard_cache.take();
        None
    };
    let mut painter = Painter::new(pixmap, scale, fonts, icons);
    painter.fill_rect(0.0, 0.0, width, height, lock_background(theme));
    let content_shown = ui.content_shown();
    background.draw(
        &mut painter,
        state,
        content_shown,
        now,
        width,
        height,
        px_w,
        px_h,
        blur_cache,
    );
    let scrim = background::scrim_alpha(state);
    if scrim > 0 {
        painter.fill_rect(
            0.0,
            0.0,
            width,
            height,
            Color::rgba(0, 0, 0, scrim),
        );
    }
    let avatar_present = !state.avatar_path.is_empty();
    let language = state.language_label();
    let battery_present = battery.present;
    let layout = build_layout(
        fonts,
        scale,
        width,
        height,
        ui,
        avatar_present,
        username,
        &language,
        battery_present,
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
    draw_top_section(
        &mut painter,
        &layout,
        width,
        scale,
        theme,
        fonts,
        opacity,
        avatar_present,
        username,
        avatar,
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
        draw_power_menu(&mut painter, power, width, now, theme);
    }
    if let Some((pix, x, y)) = volume_draw {
        let rc = Rc::new(pix);
        painter.draw_pixmap_at_opacity(&rc, x, y, 1.0);
        *volume_cache = Rc::try_unwrap(rc).ok();
    }
    if let Some((pix, x, y)) = brightness_draw {
        let rc = Rc::new(pix);
        painter.draw_pixmap_at_opacity(&rc, x, y, 1.0);
        *brightness_cache = Rc::try_unwrap(rc).ok();
    }
    if let Some((pix, x, y)) = keyboard_draw {
        let rc = Rc::new(pix);
        painter.draw_pixmap_at_opacity(&rc, x, y, 1.0);
        *keyboard_cache = Rc::try_unwrap(rc).ok();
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
            let rc = Rc::new(pix);
            painter.draw_pixmap_at_opacity(&rc, card.x, card.y, opacity);
            painter.clear_clip();
            *control_cache = Rc::try_unwrap(rc).ok();
        } else {
            *control_cache = Some(pix);
        }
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
    painter.into_pixmap()
}

fn draw_power_menu(
    painter: &mut Painter<'_>,
    power: &PowerMenu,
    output_width: f32,
    now: Instant,
    theme: &Theme,
) {
    let entries = power.entries();
    let opacity = power.opacity(now);
    if opacity <= 0.001 || entries.is_empty() {
        return;
    }
    let card = power::card_rect(output_width, entries.len(), power.y(now));
    let cat = |c: Color| fade(c, opacity);
    let radius = theme.shape_extra_large();
    let card_bg = theme.surface_container_low.with_alpha(theme.surface_alpha());
    painter.fill_rrect(card.x, card.y, card.w, card.h, radius, cat(card_bg));
    painter.stroke_rrect(
        card.x,
        card.y,
        card.w,
        card.h,
        radius,
        1.0,
        cat(theme.outline_variant_role),
    );
    for (index, entry) in entries.iter().enumerate() {
        let tile = power::tile_rect(card, index);
        let active = power.selected == index || power.hover == Some(index);
        let bg = if active {
            theme.secondary_container
        } else {
            theme.surface_container.with_alpha(theme.surface_alpha())
        };
        let fg = if active {
            theme.on_secondary_container
        } else {
            theme.on_surface
        };
        let tile_radius = theme.shape_large();
        painter.fill_rrect(tile.x, tile.y, tile.w, tile.h, tile_radius, cat(bg));
        let border = if active {
            theme.outline
        } else {
            theme.outline_variant_role
        };
        painter.stroke_rrect(tile.x, tile.y, tile.w, tile.h, tile_radius, 1.0, cat(border));
        let cx = tile.x + tile.w / 2.0;
        let icon_cy = tile.y + tile.h / 2.0 - 8.0;
        painter.draw_material_icon(entry.icon, cx, icon_cy, 34.0, cat(fg));
        let label_cy = icon_cy + 17.0 + 8.0 + 5.0;
        let letter_spacing = 2.0;
        let char_widths: Vec<f32> = entry
            .name
            .chars()
            .map(|ch| {
                let mut buf = [0u8; 4];
                let s = ch.encode_utf8(&mut buf);
                painter.text_width(s, 10.0)
            })
            .collect();
        let total: f32 = char_widths.iter().sum::<f32>()
            + letter_spacing * entry.name.chars().count().saturating_sub(1) as f32;
        let mut x = cx - total / 2.0;
        for (ch, w) in entry.name.chars().zip(char_widths.iter()) {
            let mut buf = [0u8; 4];
            let s = ch.encode_utf8(&mut buf);
            painter.draw_text_left(s, x, label_cy + 5.0, 10.0, cat(fg));
            x += w + letter_spacing;
        }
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
    let row_w = input::top_quick_row_width(battery.present);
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
    avatar_present: bool,
    username: &str,
    avatar: Option<&Pixmap>,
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
    if avatar_present {
        let ax = (width - input::AVATAR_SIZE) / 2.0;
        painter.fill_rrect(
            ax,
            y,
            input::AVATAR_SIZE,
            input::AVATAR_SIZE,
            input::AVATAR_SIZE / 2.0,
            fade(theme.surface_container_highest, opacity),
        );
        if let Some(pixmap) = avatar {
            painter.draw_pixmap_rect_opacity(
                pixmap,
                ax,
                y,
                input::AVATAR_SIZE,
                input::AVATAR_SIZE,
                input::AVATAR_SIZE / 2.0,
                true,
                opacity,
            );
        }
        painter.stroke_rrect(
            ax,
            y,
            input::AVATAR_SIZE,
            input::AVATAR_SIZE,
            input::AVATAR_SIZE / 2.0,
            2.0,
            fade(theme.outline_variant_role, opacity),
        );
        y += input::AVATAR_SIZE;
    }
    if !username.is_empty() {
        if avatar_present {
            y += input::CONTENT_SPACING;
        }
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
