use std::rc::Rc;
use std::time::Instant;

use tiny_skia::Pixmap;

use crate::bar::draw::Painter;
use crate::bar::icons::{Fonts, IconCache};
use crate::bar::launcher::state::{
    HoldSource, LauncherState, MAX_VISIBLE_ROWS, ROW_HEIGHT,
};
use crate::bar::model::{Color, LauncherResult, Theme};

pub const SEARCH_FONT_SIZE: f32 = 12.0;
pub const ITEM_FONT_SIZE: f32 = 16.0;
pub const CARD_MARGIN: f32 = 8.0;
pub const CARD_SPACING: f32 = 8.0;
pub const SEARCH_HEIGHT: f32 = 28.0;
pub const COMMAND_HEIGHT: f32 = 28.0;
const SEARCH_ICON_SIZE: f32 = 16.0;
const SEARCH_ICON_GAP: f32 = 6.0;
const SEARCH_SIDE_MARGIN: f32 = 6.0;
const ROW_ICON_SIZE: f32 = 16.0;
const ROW_ICON_TEXT_GAP: f32 = 10.0;
const ROW_RIGHT_MARGIN: f32 = 6.0;
const PIN_SLOT: f32 = 16.0;
const PIN_ICON_SIZE: f32 = 14.0;
const COMMAND_SIDE_MARGIN: f32 = 6.0;
const COMMAND_GAP: f32 = 8.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LauncherRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl LauncherRect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.w > 0.0 && self.h > 0.0 && x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LauncherRow {
    pub index: usize,
    pub rect: LauncherRect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LauncherHit {
    OutsideCard,
    InsideCard,
    Search,
    Row(usize),
    Command,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LauncherLayout {
    pub advance_m: f32,
    pub max_name_chars: usize,
    pub card: LauncherRect,
    pub search: LauncherRect,
    pub search_text: LauncherRect,
    pub list: LauncherRect,
    pub rows: Vec<LauncherRow>,
    pub command: Option<LauncherRect>,
    pub selected: Option<usize>,
    pub hover: Option<usize>,
}

impl LauncherLayout {
    pub fn hit(&self, x: f32, y: f32) -> LauncherHit {
        if !self.card.contains(x, y) {
            return LauncherHit::OutsideCard;
        }
        if self.search.contains(x, y) {
            return LauncherHit::Search;
        }
        if let Some(command) = self.command {
            if command.contains(x, y) {
                return LauncherHit::Command;
            }
        }
        if self.list.contains(x, y) {
            for row in &self.rows {
                if row.rect.contains(x, y) {
                    return LauncherHit::Row(row.index);
                }
            }
        }
        LauncherHit::InsideCard
    }

    #[cfg(test)]
    pub fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        match self.hit(x, y) {
            LauncherHit::Row(index) => Some(index),
            _ => None,
        }
    }

    pub fn blur_rect(&self) -> LauncherRect {
        LauncherRect::new(
            self.card.x + 1.0,
            self.card.y + 1.0,
            (self.card.w - 2.0).max(0.0),
            (self.card.h - 2.0).max(0.0),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LauncherMetrics {
    pub advance_m: f32,
    pub card_width: f32,
    pub max_name_chars: usize,
}

fn snap_px(value: f32, scale: f32) -> f32 {
    let d = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    (value * d).round() / d
}

pub fn launcher_metrics(advance_m: f32, scale: f32) -> LauncherMetrics {
    let advance = if advance_m.is_finite() && advance_m > 0.0 {
        advance_m
    } else {
        0.0
    };
    let (box_width, max_name_chars) = if advance > 0.0 {
        let width = (30.0 * advance).round() + 82.0;
        let chars = ((30.0 * advance - 26.0) / advance).floor().max(8.0) as usize;
        (width, chars)
    } else {
        (82.0, 8)
    };
    LauncherMetrics {
        advance_m: advance,
        card_width: snap_px(box_width, scale),
        max_name_chars,
    }
}

pub fn fit_name(name: &str, max_chars: usize) -> String {
    let chars: Vec<char> = name.chars().collect();
    if max_chars == 0 {
        return String::new();
    }
    if chars.len() <= max_chars {
        return name.to_string();
    }
    let mut out: String = chars[..max_chars - 1].iter().collect();
    out.push('…');
    out
}

pub fn highlight_ranges(positions: &[usize], char_len: usize) -> Vec<(usize, usize)> {
    let mut filtered: Vec<usize> = positions
        .iter()
        .copied()
        .filter(|position| *position < char_len)
        .collect();
    filtered.sort_unstable();
    filtered.dedup();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for position in filtered {
        if let Some(last) = ranges.last_mut() {
            if last.1 + 1 == position {
                last.1 = position;
                continue;
            }
        }
        ranges.push((position, position));
    }
    ranges
}

pub fn text_char_advance(fonts: &Fonts, scale: f32, ch: char) -> f32 {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    fonts
        .glyph(false, ch, SEARCH_FONT_SIZE * scale)
        .map(|glyph| glyph.advance / scale)
        .unwrap_or(0.0)
}

pub fn text_logical_width(fonts: &Fonts, scale: f32, text: &str) -> f32 {
    text.chars()
        .map(|ch| text_char_advance(fonts, scale, ch))
        .sum()
}

pub fn search_text_scroll(
    fonts: &Fonts,
    scale: f32,
    state: &LauncherState,
    width: f32,
) -> f32 {
    if width <= 0.0 {
        return 0.0;
    }
    let text = state.query();
    if text.is_empty() {
        return 0.0;
    }
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let cursor = state.editor.cursor().min(text.len());
    let caret_x = text_logical_width(fonts, scale, &text[..cursor]);
    let caret_w = 1.0 / scale;
    let mut scroll = 0.0;
    if caret_x > width - caret_w {
        scroll = caret_x - width + caret_w;
    }
    if caret_x < scroll {
        scroll = caret_x;
    }
    scroll
}

fn query_positions(name: &str, query: &str) -> Vec<usize> {
    let raw_len = name.chars().count();
    let lower: Vec<char> = name.to_lowercase().chars().collect();
    let mut positions = Vec::new();
    for token in query.split_whitespace() {
        let token_chars: Vec<char> = token.to_lowercase().chars().collect();
        if token_chars.is_empty() {
            continue;
        }
        if let Some((_, matched)) = crate::apps::match_token(&token_chars, &lower) {
            positions.extend(matched.into_iter().filter(|position| *position < raw_len));
        }
    }
    positions
}

pub fn format_name(
    result: &LauncherResult,
    max_chars: usize,
    query: &str,
) -> (String, Vec<(usize, usize)>) {
    let raw = if !result.name.is_empty() {
        result.name.as_str()
    } else {
        result.id.as_str()
    };
    let fitted = fit_name(raw, max_chars);
    let char_len = fitted.chars().count();
    let positions = query_positions(raw, query);
    let ranges = highlight_ranges(&positions, char_len);
    (fitted, ranges)
}

pub fn compute_layout(
    width: f32,
    height: f32,
    scale: f32,
    metrics: LauncherMetrics,
    state: &LauncherState,
    now: Instant,
    card_offset: f32,
) -> LauncherLayout {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let width = if width.is_finite() { width.max(0.0) } else { 0.0 };
    let height = if height.is_finite() { height.max(0.0) } else { 0.0 };
    let card_w = metrics.card_width;
    let list_visible = !state.results.is_empty();
    let list_h = if list_visible {
        let value = state.current_list_height(now);
        if value.is_finite() {
            value.max(0.0)
        } else {
            0.0
        }
    } else {
        0.0
    };
    let command_visible = state.command_row_visible();
    let mut content_h = SEARCH_HEIGHT;
    if list_visible {
        content_h += CARD_SPACING + list_h;
    }
    if command_visible {
        content_h += CARD_SPACING + COMMAND_HEIGHT;
    }
    let card_h = snap_px(content_h + CARD_MARGIN * 2.0, scale);
    let card_x = snap_px((width - card_w) / 2.0, scale);
    let base_y = snap_px((height - card_h) / 2.0, scale);
    let offset = if card_offset.is_finite() {
        card_offset
    } else {
        0.0
    };
    let card_y = base_y + (height / 2.0 + card_h / 2.0 + CARD_MARGIN) * offset;
    let card = LauncherRect::new(card_x, card_y, card_w, card_h);
    let content_x = card_x + CARD_MARGIN;
    let content_w = (card_w - CARD_MARGIN * 2.0).max(0.0);
    let search = LauncherRect::new(
        content_x,
        card_y + CARD_MARGIN,
        content_w,
        SEARCH_HEIGHT,
    );
    let search_text = LauncherRect::new(
        search.x + SEARCH_SIDE_MARGIN + SEARCH_ICON_SIZE + SEARCH_ICON_GAP,
        search.y,
        (search.w
            - SEARCH_SIDE_MARGIN * 2.0
            - SEARCH_ICON_SIZE
            - SEARCH_ICON_GAP)
            .max(0.0),
        search.h,
    );
    let list = LauncherRect::new(
        content_x,
        search.y + SEARCH_HEIGHT + CARD_SPACING,
        content_w,
        list_h,
    );
    let command = if command_visible {
        let y = if list_visible {
            list.y + list_h + CARD_SPACING
        } else {
            search.y + SEARCH_HEIGHT + CARD_SPACING
        };
        Some(LauncherRect::new(
            content_x,
            y,
            content_w,
            COMMAND_HEIGHT,
        ))
    } else {
        None
    };
    let scroll = if state.scroll.is_finite() {
        state.scroll.max(0.0)
    } else {
        0.0
    };
    let mut rows = Vec::new();
    if list_visible && list.h > 0.0 && !state.results.is_empty() {
        let first = (scroll / ROW_HEIGHT).floor().max(0.0) as usize;
        let last_visible = ((scroll + list.h) / ROW_HEIGHT).ceil().max(0.0) as usize;
        let end = state
            .results
            .len()
            .min(first.saturating_add(MAX_VISIBLE_ROWS))
            .min(last_visible);
        for index in first..end {
            let y = list.y + index as f32 * ROW_HEIGHT - scroll;
            rows.push(LauncherRow {
                index,
                rect: LauncherRect::new(content_x, y, content_w, ROW_HEIGHT),
            });
        }
    }
    let selected = if !state.results.is_empty() && state.selected < state.results.len() {
        Some(state.selected)
    } else {
        None
    };
    let hover = state
        .hover
        .filter(|index| *index < state.results.len());
    LauncherLayout {
        advance_m: metrics.advance_m,
        max_name_chars: metrics.max_name_chars,
        card,
        search,
        search_text,
        list,
        rows,
        command,
        selected,
        hover,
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

fn overlay(color: Color, alpha: f32) -> Color {
    Color {
        a: (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
        ..color
    }
}

fn surface_color(color: Color, theme: &Theme, opacity: f32) -> Color {
    let alpha = color.a as f32 / 255.0 * theme.surface_alpha();
    fade(
        Color {
            a: (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
            ..color
        },
        opacity,
    )
}

fn row_text_color(theme: &Theme, selected: bool) -> Color {
    if selected {
        theme.on_secondary_container
    } else {
        theme.on_surface
    }
}

fn row_match_color(theme: &Theme, selected: bool) -> Color {
    if selected {
        theme.on_secondary_container
    } else {
        theme.primary
    }
}

fn row_progress_color(theme: &Theme, selected: bool) -> Color {
    if selected {
        theme.on_secondary_container
    } else {
        theme.primary
    }
}

fn draw_centered_pixmap(
    painter: &mut Painter<'_>,
    pix: &std::rc::Rc<Pixmap>,
    cx: f32,
    cy: f32,
    size: f32,
    opacity: f32,
) {
    if opacity <= 0.0 {
        return;
    }
    if opacity >= 0.999 {
        painter.draw_pixmap_centered(pix, cx, cy, size, size);
        return;
    }
    let s = painter.scale();
    let px = (size * s).round().max(1.0);
    let x_px = (cx * s - px / 2.0).round();
    let y_px = (cy * s - px / 2.0).round();
    painter.draw_pixmap_at_opacity(pix, x_px / s, y_px / s, opacity);
}

fn draw_bold_text_left(
    painter: &mut Painter<'_>,
    text: &str,
    x: f32,
    mid_y: f32,
    size: f32,
    color: Color,
) -> f32 {
    let width = painter.draw_text_left(text, x, mid_y, size, color);
    if width <= 0.0 {
        return 0.0;
    }
    let s = painter.scale().max(0.01);
    painter.draw_text_left(text, x + 1.0 / s, mid_y, size, color);
    width
}

fn draw_highlighted_text(
    painter: &mut Painter<'_>,
    text: &str,
    ranges: &[(usize, usize)],
    x: f32,
    mid_y: f32,
    base_color: Color,
    match_color: Color,
) -> f32 {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return 0.0;
    }
    let mut cursor = 0usize;
    let mut out_x = x;
    for (start, end) in ranges {
        if *start >= chars.len() || *end >= chars.len() || start > end {
            continue;
        }
        if *start > cursor {
            let chunk: String = chars[cursor..*start].iter().collect();
            out_x += painter.draw_text_left(&chunk, out_x, mid_y, ITEM_FONT_SIZE, base_color);
        }
        if *end + 1 > cursor {
            let from = (*start).max(cursor);
            let chunk: String = chars[from..=*end].iter().collect();
            out_x +=
                draw_bold_text_left(painter, &chunk, out_x, mid_y, ITEM_FONT_SIZE, match_color);
            cursor = *end + 1;
        }
    }
    if cursor < chars.len() {
        let chunk: String = chars[cursor..].iter().collect();
        out_x += painter.draw_text_left(&chunk, out_x, mid_y, ITEM_FONT_SIZE, base_color);
    }
    out_x - x
}

fn draw_search(
    painter: &mut Painter<'_>,
    layout: &LauncherLayout,
    state: &LauncherState,
    theme: &Theme,
    scale: f32,
    opacity: f32,
    focused: bool,
) {
    let search = layout.search;
    if search.w <= 0.0 || search.h <= 0.0 {
        return;
    }
    let radius = theme.shape_full();
    let fill = fade(overlay(theme.surface_container_highest, theme.surface_alpha()), opacity);
    painter.fill_rrect(search.x, search.y, search.w, search.h, radius, fill);
    let border = if focused {
        theme.primary
    } else {
        theme.outline_role
    };
    let hairline = 1.0 / scale.max(0.01);
    painter.stroke_rrect(
        search.x,
        search.y,
        search.w,
        search.h,
        radius,
        hairline,
        fade(border, opacity),
    );
    let icon_cx = search.x + SEARCH_SIDE_MARGIN + SEARCH_ICON_SIZE / 2.0;
    let mid_y = search.y + search.h / 2.0;
    painter.draw_material_icon(
        "search",
        icon_cx,
        mid_y,
        SEARCH_ICON_SIZE,
        fade(theme.on_surface_variant, opacity),
    );
    let text_rect = layout.search_text;
    if text_rect.w <= 0.0 || text_rect.h <= 0.0 {
        return;
    }
    let editor = &state.editor;
    if editor.text.is_empty() {
        painter.draw_text_left(
            "Search",
            text_rect.x,
            mid_y,
            SEARCH_FONT_SIZE,
            fade(theme.on_surface_variant, opacity),
        );
        if focused {
            let caret_w = 1.0 / scale.max(0.01);
            painter.fill_rect(
                text_rect.x,
                mid_y - 8.0,
                caret_w,
                16.0,
                fade(theme.on_surface, opacity),
            );
        }
        return;
    }
    let query = editor.text.as_str();
    let cursor = editor.cursor().min(query.len());
    let selection = editor.selection();
    let caret_x = painter.text_width(&query[..cursor], SEARCH_FONT_SIZE);
    let caret_w = 1.0 / scale.max(0.01);
    let mut scroll = 0.0;
    if caret_x > text_rect.w - caret_w {
        scroll = caret_x - text_rect.w + caret_w;
    }
    if caret_x < scroll {
        scroll = caret_x;
    }
    painter.set_clip_rounded(
        (text_rect.x * scale).round(),
        (text_rect.y * scale).round(),
        (text_rect.w * scale).round().max(1.0),
        (text_rect.h * scale).round().max(1.0),
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
    );
    if let Some((start, end)) = selection {
        let start = start.min(query.len());
        let end = end.min(query.len());
        let sx = painter.text_width(&query[..start], SEARCH_FONT_SIZE);
        let ex = painter.text_width(&query[..end], SEARCH_FONT_SIZE);
        if ex > sx {
            painter.fill_rect(
                text_rect.x + sx - scroll,
                mid_y - 8.0,
                ex - sx,
                16.0,
                fade(overlay(theme.primary, 0.4), opacity),
            );
        }
    }
    let base_color = fade(theme.on_surface, opacity);
    let selected_color = fade(theme.on_primary, opacity);
    if let Some((start, end)) = selection {
        let start = start.min(query.len());
        let end = end.min(query.len());
        let mut x = text_rect.x - scroll;
        if start > 0 {
            x += painter.draw_text_left(&query[..start], x, mid_y, SEARCH_FONT_SIZE, base_color);
        }
        if end > start {
            x += painter.draw_text_left(
                &query[start..end],
                x,
                mid_y,
                SEARCH_FONT_SIZE,
                selected_color,
            );
        }
        if end < query.len() {
            painter.draw_text_left(&query[end..], x, mid_y, SEARCH_FONT_SIZE, base_color);
        }
    } else {
        painter.draw_text_left(
            query,
            text_rect.x - scroll,
            mid_y,
            SEARCH_FONT_SIZE,
            base_color,
        );
    }
    if focused {
        painter.fill_rect(
            text_rect.x + caret_x - scroll,
            mid_y - 8.0,
            caret_w,
            16.0,
            fade(theme.on_surface, opacity),
        );
    }
    painter.clear_clip();
}

fn draw_list(
    painter: &mut Painter<'_>,
    layout: &LauncherLayout,
    state: &LauncherState,
    theme: &Theme,
    row_icons: &[Option<Rc<Pixmap>>],
    now: Instant,
    opacity: f32,
) {
    let list = layout.list;
    if state.results.is_empty() || list.h <= 0.0 || list.w <= 0.0 {
        return;
    }
    let s = painter.scale().max(0.01);
    painter.set_clip_rounded(
        (list.x * s).round(),
        (list.y * s).round(),
        (list.w * s).round().max(1.0),
        (list.h * s).round().max(1.0),
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
    );
    let radius = theme.shape_small();
    if layout.selected.is_some() {
        let y = list.y - state.scroll + state.highlight_y(now);
        painter.fill_rrect(
            list.x,
            y,
            list.w,
            ROW_HEIGHT,
            radius,
            fade(theme.secondary_container, opacity),
        );
    }
    if let Some(hover) = layout.hover {
        let y = list.y + hover as f32 * ROW_HEIGHT - state.scroll;
        painter.fill_rrect(
            list.x,
            y,
            list.w,
            ROW_HEIGHT,
            radius,
            fade(overlay(theme.on_surface, 0.08), opacity),
        );
    }
    let holding_index = if state.hold_progress_visible(now) {
        state.hold_index()
    } else {
        None
    };
    let hold_progress = state.hold_progress(now);
    let hold_active = state
        .hold
        .as_ref()
        .is_some_and(|hold| matches!(hold.source, HoldSource::Kbd | HoldSource::Mouse));
    for (slot, row) in layout.rows.iter().enumerate() {
        let Some(result) = state.results.get(row.index) else {
            continue;
        };
        let rect = row.rect;
        let selected = layout.selected == Some(row.index);
        let mid_y = rect.y + rect.h / 2.0;
        if let Some(icon) = row_icons.get(slot).and_then(|icon| icon.as_ref()) {
            let cx = rect.x + ROW_ICON_SIZE / 2.0;
            draw_centered_pixmap(painter, icon, cx, mid_y, ROW_ICON_SIZE, opacity);
        }
        let pinned = state.is_pinned(result);
        let text_x = rect.x + ROW_ICON_SIZE + ROW_ICON_TEXT_GAP;
        let (name, ranges) = format_name(result, layout.max_name_chars, state.query());
        let base_color = fade(row_text_color(theme, selected), opacity);
        let match_color = fade(row_match_color(theme, selected), opacity);
        draw_highlighted_text(
            painter,
            &name,
            &ranges,
            text_x,
            mid_y,
            base_color,
            match_color,
        );
        if pinned {
            let pin_cx = rect.x + rect.w - ROW_RIGHT_MARGIN - PIN_SLOT / 2.0;
            painter.draw_material_icon(
                "push_pin",
                pin_cx,
                mid_y,
                PIN_ICON_SIZE,
                fade(row_text_color(theme, selected), opacity),
            );
        }
        if hold_active && holding_index == Some(row.index) {
            let width = rect.w * hold_progress.clamp(0.0, 1.0);
            if width > 0.0 {
                painter.fill_rect(
                    rect.x,
                    rect.y + rect.h - 2.0,
                    width,
                    2.0,
                    fade(row_progress_color(theme, selected), opacity),
                );
            }
        }
    }
    painter.clear_clip();
}

fn draw_command(
    painter: &mut Painter<'_>,
    layout: &LauncherLayout,
    state: &LauncherState,
    theme: &Theme,
    scale: f32,
    opacity: f32,
) {
    let Some(command) = layout.command else {
        return;
    };
    if command.w <= 0.0 || command.h <= 0.0 {
        return;
    }
    let radius = theme.shape_medium();
    let hairline = 1.0 / scale.max(0.01);
    painter.stroke_rrect(
        command.x,
        command.y,
        command.w,
        command.h,
        radius,
        hairline,
        fade(theme.outline_variant_role, opacity),
    );
    let mid_y = command.y + command.h / 2.0;
    let label = "Run command";
    let label_x = command.x + COMMAND_SIDE_MARGIN;
    let label_w = painter.draw_text_left(
        label,
        label_x,
        mid_y,
        ITEM_FONT_SIZE,
        fade(theme.primary, opacity),
    );
    let query_x = label_x + label_w + COMMAND_GAP;
    let query_w = command.w - COMMAND_SIDE_MARGIN * 2.0 - label_w - COMMAND_GAP;
    if query_w > 0.0 {
        let fitted = fit_name(state.query(), layout.max_name_chars);
        painter.draw_text_elided(
            &fitted,
            query_x,
            mid_y,
            ITEM_FONT_SIZE,
            fade(theme.on_surface, opacity),
            query_w,
        );
    }
}

pub fn card_pixel_bounds(
    layout: &LauncherLayout,
    scale: f32,
) -> Option<(i32, i32, i32, i32)> {
    let card = layout.card;
    if card.w <= 0.0 || card.h <= 0.0 || !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let x0 = (card.x * scale).floor() as i32 - 1;
    let y0 = (card.y * scale).floor() as i32 - 1;
    let x1 = (card.x * scale + card.w * scale).ceil() as i32 + 1;
    let y1 = y0 + (card.h * scale).ceil() as i32 + 3;
    if x0 >= x1 || y0 >= y1 {
        None
    } else {
        Some((x0, y0, x1, y1))
    }
}

pub fn draw_launcher(
    state: &LauncherState,
    theme: &Theme,
    fonts: &Fonts,
    icons: &mut IconCache,
    width: f32,
    height: f32,
    scale: f32,
    now: Instant,
    card_offset: f32,
    focused: bool,
    reuse: Option<Pixmap>,
) -> (Pixmap, LauncherLayout) {
    draw_launcher_inner(
        state,
        theme,
        fonts,
        icons,
        width,
        height,
        scale,
        now,
        card_offset,
        focused,
        reuse,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn draw_launcher_cached(
    state: &LauncherState,
    theme: &Theme,
    fonts: &Fonts,
    icons: &mut IconCache,
    width: f32,
    height: f32,
    scale: f32,
    now: Instant,
    card_offset: f32,
    focused: bool,
    reuse: Option<Pixmap>,
) -> (Pixmap, LauncherLayout) {
    draw_launcher_inner(
        state,
        theme,
        fonts,
        icons,
        width,
        height,
        scale,
        now,
        card_offset,
        focused,
        reuse,
        true,
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_launcher_inner(
    state: &LauncherState,
    theme: &Theme,
    fonts: &Fonts,
    icons: &mut IconCache,
    width: f32,
    height: f32,
    scale: f32,
    now: Instant,
    card_offset: f32,
    focused: bool,
    reuse: Option<Pixmap>,
    keep_cached: bool,
) -> (Pixmap, LauncherLayout) {
    let s = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let logical_w = if width.is_finite() { width.max(0.0) } else { 0.0 };
    let logical_h = if height.is_finite() { height.max(0.0) } else { 0.0 };
    let metrics = {
        let advance = if fonts.text.is_some() {
            fonts
                .glyph(false, 'M', ITEM_FONT_SIZE * s)
                .map(|glyph| glyph.advance / s)
                .unwrap_or(0.0)
        } else {
            0.0
        };
        launcher_metrics(advance, s)
    };
    let layout = compute_layout(
        logical_w,
        logical_h,
        s,
        metrics,
        state,
        now,
        card_offset,
    );
    let opacity = 1.0;
    if opacity <= 0.0 || logical_w <= 0.0 || logical_h <= 0.0 {
        let pixmap = Pixmap::new(1, 1).unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
        return (pixmap, layout);
    }
    let Some((x0, y0, x1, y1)) = card_pixel_bounds(&layout, s) else {
        let pixmap = Pixmap::new(1, 1).unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
        return (pixmap, layout);
    };
    let pw = (x1 - x0).max(1) as u32;
    let ph = (y1 - y0).max(1) as u32;
    let reuse = reuse.filter(|pix| pix.width() == pw && pix.height() == ph);
    if keep_cached {
        if let Some(pix) = reuse {
            return (pix, layout);
        }
    }
    let mut pixmap = reuse.unwrap_or_else(|| {
        Pixmap::new(pw, ph).unwrap_or_else(|| Pixmap::new(1, 1).unwrap())
    });
    pixmap.fill(tiny_skia::Color::TRANSPARENT);
    let icon_px = (ROW_ICON_SIZE * s).round().max(1.0) as u32;
    let row_icons: Vec<Option<Rc<Pixmap>>> = layout
        .rows
        .iter()
        .map(|row| {
            let result = state.results.get(row.index)?;
            let icon_name = if result.icon.is_empty() {
                "application-x-executable"
            } else {
                result.icon.as_str()
            };
            icons
                .themed_pixmap(icon_name, icon_px)
                .or_else(|| icons.themed_pixmap("application-x-executable", icon_px))
        })
        .collect();
    let mut painter = Painter::new(pixmap, s, fonts, icons);
    painter.set_offset_px(-x0 as f32, -y0 as f32);
    let card = layout.card;
    let radius = theme.shape_extra_large();
    let hairline = 1.0 / s;
    if card.w > 0.0 && card.h > 0.0 {
        painter.fill_rrect(
            card.x,
            card.y,
            card.w,
            card.h,
            radius,
            surface_color(theme.surface_container_low, theme, opacity),
        );
        painter.stroke_rrect(
            card.x,
            card.y,
            card.w,
            card.h,
            radius,
            hairline,
            fade(theme.primary, opacity),
        );
    }
    draw_list(
        &mut painter,
        &layout,
        state,
        theme,
        &row_icons,
        now,
        opacity,
    );
    draw_search(&mut painter, &layout, state, theme, s, opacity, focused);
    draw_command(&mut painter, &layout, state, theme, s, opacity);
    (painter.into_pixmap(), layout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn base() -> Instant {
        Instant::now()
    }

    fn result(id: &str, name: &str) -> LauncherResult {
        LauncherResult {
            id: id.to_string(),
            name: name.to_string(),
            icon: String::new(),
            exec_string: String::new(),
            positions: Vec::new(),
        }
    }

    fn results(count: usize) -> Vec<LauncherResult> {
        (0..count)
            .map(|index| result(&format!("app-{index}"), &format!("App {index}")))
            .collect()
    }

    fn state_with(results_list: Vec<LauncherResult>, now: Instant) -> LauncherState {
        let mut state = LauncherState::new();
        state.results_changed(&results_list, &[], now);
        state.list_height_anim = None;
        state
    }

    #[test]
    fn metrics_match_qml_formula() {
        let metrics = launcher_metrics(7.0, 1.0);
        assert_eq!(metrics.card_width, 292.0);
        assert_eq!(metrics.max_name_chars, 26);
        let metrics = launcher_metrics(7.0, 2.0);
        assert_eq!(metrics.card_width, 292.0);
        let fallback = launcher_metrics(0.0, 1.0);
        assert_eq!(fallback.card_width, 82.0);
        assert_eq!(fallback.max_name_chars, 8);
    }

    #[test]
    fn fit_and_highlight_ranges_match_qml() {
        assert_eq!(fit_name("Firefox", 8), "Firefox");
        assert_eq!(fit_name("Application", 8), "Applica…");
        let fitted = fit_name("Application", 8);
        assert_eq!(fitted.chars().count(), 8);
        assert!(fitted.ends_with('…'));
        let ranges = highlight_ranges(&[5, 1, 2, 2, 3, 9, 100], 8);
        assert_eq!(ranges, vec![(1, 3), (5, 5)]);
        let item = result("app", "Application");
        let (name, ranges) = format_name(&item, 8, "app cat");
        assert_eq!(name, "Applica…");
        assert_eq!(ranges, vec![(0, 2), (5, 7)]);
        let item = result("app", "Firefox Nightly");
        let (name, ranges) = format_name(&item, 30, "fire night");
        assert_eq!(name, "Firefox Nightly");
        assert_eq!(ranges, vec![(0, 3), (8, 12)]);
    }

    #[test]
    fn layout_caps_rows_and_shows_command_only_for_empty_results() {
        let now = base();
        let metrics = launcher_metrics(7.0, 1.0);
        let state = state_with(results(20), now);
        let layout = compute_layout(800.0, 600.0, 1.0, metrics, &state, now, 0.0);
        assert_eq!(layout.list.h, 15.0 * ROW_HEIGHT);
        assert_eq!(layout.rows.len(), 15);
        assert!(layout.command.is_none());
        assert_eq!(layout.card.h, 28.0 + 8.0 + 420.0 + 16.0);
        assert_eq!(layout.card.x, ((800.0_f32 - 292.0) / 2.0).round());
        assert_eq!(layout.card.y, ((600.0 - layout.card.h) / 2.0).round());

        let mut empty = LauncherState::new();
        let layout = compute_layout(800.0, 600.0, 1.0, metrics, &empty, now, 0.0);
        assert_eq!(layout.list.h, 0.0);
        assert!(layout.rows.is_empty());
        assert!(layout.command.is_none());
        assert_eq!(layout.card.h, 44.0);

        empty.set_query("run", now);
        let layout = compute_layout(800.0, 600.0, 1.0, metrics, &empty, now, 0.0);
        let command = layout.command.expect("command row visible");
        assert_eq!(command.h, 28.0);
        assert_eq!(command.y, layout.search.y + 28.0 + 8.0);
        assert_eq!(layout.card.h, 28.0 + 8.0 + 28.0 + 16.0);
    }

    #[test]
    fn layout_hit_testing_handles_scroll_and_card_regions() {
        let now = base();
        let metrics = launcher_metrics(7.0, 1.0);
        let mut state = state_with(results(20), now);
        state.scroll = 40.0;
        let layout = compute_layout(800.0, 600.0, 1.0, metrics, &state, now, 0.0);
        let first_index = layout.rows[0].index;
        assert_eq!(first_index, 1);
        let row = layout.rows[0].rect;
        let x = row.x + row.w / 2.0;
        let y = row.y + row.h / 2.0;
        assert_eq!(layout.hit(x, y), LauncherHit::Row(1));
        assert_eq!(layout.row_at(x, y), Some(1));
        assert_eq!(
            layout.hit(layout.search.x + 2.0, layout.search.y + 2.0),
            LauncherHit::Search
        );
        assert_eq!(
            layout.hit(layout.card.x + 1.0, layout.card.y + 1.0),
            LauncherHit::InsideCard
        );
        assert_eq!(layout.hit(0.0, 0.0), LauncherHit::OutsideCard);

        let mut command_state = LauncherState::new();
        command_state.set_query("echo", now);
        let command_layout =
            compute_layout(800.0, 600.0, 1.0, metrics, &command_state, now, 0.0);
        let command = command_layout.command.unwrap();
        assert_eq!(
            command_layout.hit(
                command.x + command.w / 2.0,
                command.y + command.h / 2.0
            ),
            LauncherHit::Command
        );
    }

    fn test_theme() -> Theme {
        Theme::default()
    }

    #[test]
    fn search_scroll_tracks_cursor_overflow() {
        let fonts = Fonts::load();
        let now = base();
        let mut state = LauncherState::new();
        state.set_query("abcdef", now);
        let width = text_logical_width(&fonts, 1.0, "abc");
        let expected = text_logical_width(&fonts, 1.0, "def") + 1.0;
        let scroll = search_text_scroll(&fonts, 1.0, &state, width);
        assert!((scroll - expected).abs() < 0.01, "scroll {scroll} expected {expected}");
        state.editor.set_cursor(0, false);
        assert_eq!(search_text_scroll(&fonts, 1.0, &state, width), 0.0);
    }

    #[test]
    fn colors_select_pin_and_row_roles() {
        let theme = test_theme();
        assert_eq!(row_text_color(&theme, true), theme.on_secondary_container);
        assert_eq!(row_text_color(&theme, false), theme.on_surface);
        assert_eq!(row_match_color(&theme, true), theme.on_secondary_container);
        assert_eq!(row_match_color(&theme, false), theme.primary);
        assert_eq!(row_progress_color(&theme, true), theme.on_secondary_container);
        assert_eq!(row_progress_color(&theme, false), theme.primary);
    }

    #[test]
    fn draw_launcher_renders_pin_hover_and_selection() {
        let now = base();
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = test_theme();
        let mut state = state_with(vec![result("a", "A"), result("b", "B")], now);
        state.hover = Some(1);
        let (plain, layout) = draw_launcher(
            &state,
            &theme,
            &fonts,
            &mut icons,
            400.0,
            300.0,
            1.0,
            now,
            0.0,
            true,
            None,
        );
        assert!(plain.width() > 0);
        let (origin_x, origin_y, _, _) = card_pixel_bounds(&layout, 1.0).unwrap();
        let selected_y = layout.rows[0].rect.y + layout.rows[0].rect.h / 2.0;
        let sample_x = layout.rows[0].rect.x + layout.rows[0].rect.w - 8.0;
        let selected = plain
            .pixel(
                (sample_x.round() as i32 - origin_x) as u32,
                (selected_y.round() as i32 - origin_y) as u32,
            )
            .unwrap();
        assert_eq!(
            (selected.red(), selected.green(), selected.blue(), selected.alpha()),
            (
                theme.secondary_container.r,
                theme.secondary_container.g,
                theme.secondary_container.b,
                255
            )
        );
        let hover_y = layout.rows[1].rect.y + layout.rows[1].rect.h / 2.0;
        let hover = plain
            .pixel(
                (sample_x.round() as i32 - origin_x) as u32,
                (hover_y.round() as i32 - origin_y) as u32,
            )
            .unwrap();
        assert_eq!(hover.alpha(), 255);
        assert_ne!(
            (hover.red(), hover.green(), hover.blue()),
            (
                theme.secondary_container.r,
                theme.secondary_container.g,
                theme.secondary_container.b
            )
        );
        let mut pinned_state = state_with(vec![result("a", "A")], now);
        pinned_state.pinned_ids = vec!["a".to_string()];
        let (pinned, pinned_layout) = draw_launcher(
            &pinned_state,
            &theme,
            &fonts,
            &mut icons,
            400.0,
            300.0,
            1.0,
            now,
            0.0,
            true,
            None,
        );
        let (unpinned, unpinned_layout) = draw_launcher(
            &state_with(vec![result("a", "A")], now),
            &theme,
            &fonts,
            &mut icons,
            400.0,
            300.0,
            1.0,
            now,
            0.0,
            true,
            None,
        );
        let pin_rect = pinned_layout.rows[0].rect;
        let unpin_rect = unpinned_layout.rows[0].rect;
        let (pinned_x, pinned_y, _, _) = card_pixel_bounds(&pinned_layout, 1.0).unwrap();
        let (unpinned_x, unpinned_y, _, _) = card_pixel_bounds(&unpinned_layout, 1.0).unwrap();
        let x0 = (pin_rect.x + pin_rect.w - 22.0).round().max(0.0) as u32;
        let x1 = (pin_rect.x + pin_rect.w - 6.0).round().max(0.0) as u32;
        let y0 = (pin_rect.y + 4.0).round().max(0.0) as u32;
        let y1 = (pin_rect.y + pin_rect.h - 4.0).round().max(0.0) as u32;
        let mut diff = 0u32;
        for y in y0..y1 {
            for x in x0..x1 {
                if unpin_rect.x == pin_rect.x && unpin_rect.y == pin_rect.y {
                    let a = pinned
                        .pixel((x as i32 - pinned_x) as u32, (y as i32 - pinned_y) as u32)
                        .unwrap();
                    let b = unpinned
                        .pixel((x as i32 - unpinned_x) as u32, (y as i32 - unpinned_y) as u32)
                        .unwrap();
                    if (a.red(), a.green(), a.blue(), a.alpha())
                        != (b.red(), b.green(), b.blue(), b.alpha())
                    {
                        diff += 1;
                    }
                }
            }
        }
        assert!(diff > 0, "pinned row should draw a pin indicator");
    }

    #[test]
    fn scaled_list_clip_covers_full_row() {
        let now = base();
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = test_theme();
        let state = state_with(vec![result("a", "Alpha")], now);
        let (pixmap, layout) = draw_launcher(
            &state,
            &theme,
            &fonts,
            &mut icons,
            800.0,
            600.0,
            2.0,
            now,
            0.0,
            true,
            None,
        );
        let row = layout.rows[0].rect;
        let (origin_x, origin_y, _, _) = card_pixel_bounds(&layout, 2.0).unwrap();
        let x = ((row.x + row.w - 4.0) * 2.0).round() as i32 - origin_x;
        let y = ((row.y + row.h / 2.0) * 2.0).round() as i32 - origin_y;
        let pixel = pixmap.pixel(x as u32, y as u32).unwrap();
        assert_eq!(
            (pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()),
            (
                theme.secondary_container.r,
                theme.secondary_container.g,
                theme.secondary_container.b,
                255
            )
        );
    }

    #[test]
    fn draw_launcher_handles_empty_missing_icon_and_zero_size() {
        let now = base();
        let fonts = Fonts::load();
        let mut icons = IconCache::new();
        let theme = test_theme();
        let mut state = state_with(
            vec![LauncherResult {
                id: String::new(),
                name: String::new(),
                icon: "missing-icon-name-that-does-not-exist".to_string(),
                exec_string: String::new(),
                positions: vec![0, 500],
            }],
            now,
        );
        state.list_height = 28.0;
        let (pixmap, _) = draw_launcher(
            &state,
            &theme,
            &fonts,
            &mut icons,
            320.0,
            200.0,
            1.0,
            now,
            0.0,
            false,
            None,
        );
        assert!(pixmap.width() > 0);
        let empty = LauncherState::new();
        let (zero, layout) = draw_launcher(
            &empty,
            &theme,
            &fonts,
            &mut icons,
            0.0,
            0.0,
            1.0,
            now,
            0.0,
            false,
            None,
        );
        assert_eq!(zero.width(), 1);
        assert_eq!(zero.height(), 1);
        assert_eq!(layout.card.h, 44.0);
        let mut animation = state;
        animation.list_height_anim = Some(crate::bar::launcher::state::FloatAnim {
            from: 0.0,
            to: 28.0,
            started_at: now,
            duration: Duration::from_millis(70),
        });
        let layout = compute_layout(
            320.0,
            200.0,
            1.0,
            launcher_metrics(7.0, 1.0),
            &animation,
            now,
            0.0,
        );
        assert!(layout.list.h >= 0.0);
    }
}
