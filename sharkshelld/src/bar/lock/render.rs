use std::time::Instant;

use tiny_skia::Pixmap;

use super::background::{self, BlurCache, LockBackground};
use super::input::{self, LayoutMetrics, LockLayout};
use super::session::UiSession;
use crate::bar::draw::{self, Painter};
use crate::bar::icons::{Fonts, IconCache};
use crate::bar::model::{Color, DaemonState, Theme};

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

pub(super) fn build_layout(
    fonts: &Fonts,
    scale: f32,
    width: f32,
    height: f32,
    ui: &UiSession,
    avatar_present: bool,
    username: &str,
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
    LockLayout::compute(width, height, &metrics)
}

pub(super) struct LockScene<'a> {
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    pub now: Instant,
    pub state: &'a DaemonState,
    pub ui: &'a UiSession,
    pub clock_text: &'a str,
    pub username: &'a str,
    pub avatar: Option<&'a Pixmap>,
    pub fonts: &'a Fonts,
    pub icons: &'a mut IconCache,
    pub background: &'a LockBackground,
    pub blur_cache: &'a mut Option<BlurCache>,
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
        ui,
        clock_text,
        username,
        avatar,
        fonts,
        icons,
        background,
        blur_cache,
    } = scene;
    let theme = &state.theme;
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
    let layout = build_layout(fonts, scale, width, height, ui, avatar_present, username, now);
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
    painter.set_clip_rounded(top.x, top.y, top.w, top.h, 0.0, 0.0, 0.0, 0.0, 0.0);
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
    painter.set_clip_rounded(
        bottom.x,
        bottom.y,
        bottom.w,
        bottom.h,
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
