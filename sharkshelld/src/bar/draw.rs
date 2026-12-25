use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapMut, PixmapPaint, Rect, Stroke,
    Transform,
};

use crate::icons::{material_codepoint, Fonts, IconCache};
use crate::model::{
    clamp_pct, AudioState, BatteryState, Color, DaemonState, VisMode, VisSettings,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HitKind {
    Workspace(i64),
    Clock,
    Visualizer,
    Tray(String),
    Language,
    Quick,
}

#[derive(Clone, Debug)]
pub struct HitBox {
    pub kind: HitKind,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl HitBox {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub hits: Vec<HitBox>,
}

impl Layout {
    pub fn hit_at(&self, x: f32, y: f32) -> Option<HitKind> {
        self.hits
            .iter()
            .rev()
            .find(|h| h.contains(x, y))
            .map(|h| h.kind.clone())
    }
}

#[derive(Clone, Debug)]
pub struct TrayEntry {
    pub key: String,
    pub pixmap: Option<Pixmap>,
}

pub struct BarData<'a> {
    pub state: &'a DaemonState,
    pub audio: &'a AudioState,
    pub battery: &'a BatteryState,
    pub vis: &'a VisSettings,
    pub vis_visible: bool,
    pub vis_levels: &'a [f64],
    pub vis_wave: &'a [f64],
    pub tray: &'a [TrayEntry],
    pub clock_text: &'a str,
    pub screen: Option<&'a str>,
}

pub struct Painter<'a> {
    pixmap: Pixmap,
    scale: f32,
    fonts: &'a Fonts,
    icons: &'a mut IconCache,
}

impl<'a> Painter<'a> {
    fn paint(&self, color: Color) -> Paint<'static> {
        let mut paint = Paint::default();
        paint.anti_alias = true;
        paint.set_color_rgba8(color.r, color.g, color.b, color.a);
        paint
    }

    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        if color.a == 0 || w <= 0.0 || h <= 0.0 {
            return;
        }
        let s = self.scale;
        let Some(rect) = Rect::from_xywh(x * s, y * s, w * s, h * s) else {
            return;
        };
        let paint = self.paint(color);
        self.pixmap
            .as_mut()
            .fill_rect(rect, &paint, Transform::identity(), None);
    }

    fn fill_rrect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: Color) {
        if color.a == 0 || w <= 0.0 || h <= 0.0 {
            return;
        }
        let s = self.scale;
        let (x, y, w, h) = (x * s, y * s, w * s, h * s);
        let r = (radius * s).max(0.0).min(w / 2.0).min(h / 2.0);
        if r <= 0.01 {
            self.fill_rect(x / s, y / s, w / s, h / s, color);
            return;
        }
        let mut pb = PathBuilder::new();
        pb.move_to(x + r, y);
        pb.line_to(x + w - r, y);
        pb.quad_to(x + w, y, x + w, y + r);
        pb.line_to(x + w, y + h - r);
        pb.quad_to(x + w, y + h, x + w - r, y + h);
        pb.line_to(x + r, y + h);
        pb.quad_to(x, y + h, x, y + h - r);
        pb.line_to(x, y + r);
        pb.quad_to(x, y, x + r, y);
        pb.close();
        let Some(path) = pb.finish() else { return };
        let paint = self.paint(color);
        self.pixmap.as_mut().fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    fn text_font(&self) -> Option<&'a fontdue::Font> {
        self.fonts.text.as_ref()
    }

    fn material_font(&self) -> Option<&'a fontdue::Font> {
        self.fonts.material.as_ref()
    }

    fn text_width(&self, text: &str, size: f32) -> f32 {
        let Some(font) = self.text_font() else {
            return 0.0;
        };
        let px = size * self.scale;
        let mut width = 0.0;
        for ch in text.chars() {
            width += font.metrics(ch, px).advance_width;
        }
        width / self.scale
    }

    fn line_metrics(font: &fontdue::Font, px: f32) -> (f32, f32) {
        font.horizontal_line_metrics(px)
            .map(|m| (m.ascent, m.descent))
            .unwrap_or((px * 0.8, -px * 0.2))
    }

    fn blend_glyph(&mut self, metrics: fontdue::Metrics, bitmap: &[u8], gx: i32, gy: i32, color: Color) {
        if color.a == 0 || metrics.width == 0 || metrics.height == 0 {
            return;
        }
        let pw = self.pixmap.width() as i32;
        let ph = self.pixmap.height() as i32;
        let data = self.pixmap.data_mut();
        let src_a = color.a as f32 / 255.0;
        let sr = color.r as f32 * src_a;
        let sg = color.g as f32 * src_a;
        let sb = color.b as f32 * src_a;
        for row in 0..metrics.height {
            let py = gy + row as i32;
            if py < 0 || py >= ph {
                continue;
            }
            for col in 0..metrics.width {
                let px = gx + col as i32;
                if px < 0 || px >= pw {
                    continue;
                }
                let cov = bitmap[row * metrics.width + col] as f32 / 255.0;
                let a = src_a * cov;
                if a <= 0.0 {
                    continue;
                }
                let idx = ((py * pw + px) * 4) as usize;
                let inv = 1.0 - a;
                let dr = data[idx] as f32;
                let dg = data[idx + 1] as f32;
                let db = data[idx + 2] as f32;
                let da = data[idx + 3] as f32;
                data[idx] = (sr * cov + dr * inv).round().clamp(0.0, 255.0) as u8;
                data[idx + 1] = (sg * cov + dg * inv).round().clamp(0.0, 255.0) as u8;
                data[idx + 2] = (sb * cov + db * inv).round().clamp(0.0, 255.0) as u8;
                data[idx + 3] = ((a * 255.0) + da * inv).round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    fn draw_text_left(&mut self, text: &str, x: f32, mid_y: f32, size: f32, color: Color) -> f32 {
        let Some(font) = self.text_font() else {
            return 0.0;
        };
        if text.is_empty() || color.a == 0 {
            return 0.0;
        }
        let px = size * self.scale;
        let (ascent, descent) = Self::line_metrics(font, px);
        let baseline = (mid_y * self.scale + (ascent + descent) / 2.0).round();
        let mut cursor = x * self.scale;
        let mut advances = Vec::new();
        for ch in text.chars() {
            advances.push((ch, font.metrics(ch, px).advance_width));
        }
        for (ch, advance) in advances {
            let (metrics, bitmap) = font.rasterize(ch, px);
            let gx = (cursor + metrics.xmin as f32).round() as i32;
            let gy = (baseline - (metrics.ymin as f32 + metrics.height as f32)).round() as i32;
            self.blend_glyph(metrics, &bitmap, gx, gy, color);
            cursor += advance;
        }
        (cursor - x * self.scale) / self.scale
    }

    fn draw_text_centered(&mut self, text: &str, center_x: f32, mid_y: f32, size: f32, color: Color) {
        let w = self.text_width(text, size);
        self.draw_text_left(text, center_x - w / 2.0, mid_y, size, color);
    }

    fn draw_text_elided(
        &mut self,
        text: &str,
        x: f32,
        mid_y: f32,
        size: f32,
        color: Color,
        max_width: f32,
    ) -> f32 {
        if self.text_width(text, size) <= max_width {
            return self.draw_text_left(text, x, mid_y, size, color);
        }
        let mut out = String::new();
        for ch in text.chars() {
            let mut candidate = out.clone();
            candidate.push(ch);
            candidate.push('…');
            if self.text_width(&candidate, size) > max_width {
                break;
            }
            out.push(ch);
        }
        out.push('…');
        self.draw_text_left(&out, x, mid_y, size, color)
    }

    fn draw_glyph_centered(&mut self, ch: char, cx: f32, cy: f32, size: f32, color: Color) -> bool {
        let Some(font) = self.material_font() else {
            return false;
        };
        let px = size * self.scale;
        let (metrics, bitmap) = font.rasterize(ch, px);
        if metrics.width == 0 || metrics.height == 0 {
            return false;
        }
        let left = cx * self.scale - metrics.width as f32 / 2.0;
        let top = cy * self.scale - metrics.height as f32 / 2.0;
        self.blend_glyph(
            metrics,
            &bitmap,
            left.round() as i32,
            top.round() as i32,
            color,
        );
        true
    }

    fn draw_material_icon(&mut self, name: &str, cx: f32, cy: f32, size: f32, color: Color) {
        if let Some(cp) = material_codepoint(name) {
            if let Some(ch) = char::from_u32(cp) {
                if self.draw_glyph_centered(ch, cx, cy, size, color) {
                    return;
                }
            }
        }
        let px = (size * self.scale).round().max(1.0) as u32;
        if let Some(pix) = self.icons.themed_pixmap(name, px) {
            self.draw_pixmap_centered(&pix, cx, cy, size, size);
        }
    }

    fn draw_pixmap_centered(&mut self, pix: &Pixmap, cx: f32, cy: f32, w: f32, h: f32) {
        let s = self.scale;
        let dw = (w * s).round() as i32;
        let dh = (h * s).round() as i32;
        let x = (cx * s - dw as f32 / 2.0).round() as i32;
        let y = (cy * s - dh as f32 / 2.0).round() as i32;
        let pw = pix.width() as f32;
        let ph = pix.height() as f32;
        if pw <= 0.0 || ph <= 0.0 {
            return;
        }
        let k = (dw as f32 / pw).min(dh as f32 / ph);
        let ox = x as f32 + (dw as f32 - pw * k) / 2.0;
        let oy = y as f32 + (dh as f32 - ph * k) / 2.0;
        let paint = PixmapPaint {
            quality: tiny_skia::FilterQuality::Bicubic,
            ..Default::default()
        };
        let (w0, h0) = (self.pixmap.width(), self.pixmap.height());
        let mut canvas = PixmapMut::from_bytes(self.pixmap.data_mut(), w0, h0).unwrap();
        canvas.draw_pixmap(
            x,
            y,
            pix.as_ref(),
            &paint,
            Transform::from_row(k, 0.0, 0.0, k, ox - x as f32, oy - y as f32),
            None,
        );
    }

    fn stroke_polyline(&mut self, points: &[(f32, f32)], width: f32, color: Color) {
        if points.len() < 2 || color.a == 0 {
            return;
        }
        let s = self.scale;
        let mut pb = PathBuilder::new();
        pb.move_to(points[0].0 * s, points[0].1 * s);
        for &(px, py) in &points[1..] {
            pb.line_to(px * s, py * s);
        }
        let Some(path) = pb.finish() else { return };
        let paint = self.paint(color);
        let stroke = Stroke {
            width: width * s,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        self.pixmap.as_mut().stroke_path(
            &path,
            &paint,
            &stroke,
            Transform::identity(),
            None,
        );
    }
}

pub fn draw_bar(data: &BarData<'_>, fonts: &Fonts, icons: &mut IconCache, width: f32, height: f32, scale: f32, hover: Option<&HitKind>) -> (Pixmap, Layout) {
    let pw = (width * scale).round().max(1.0) as u32;
    let ph = (height * scale).round().max(1.0) as u32;
    let mut pixmap = Pixmap::new(pw, ph).unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
    pixmap.fill(tiny_skia::Color::TRANSPARENT);
    let mut layout = Layout::default();
    let state = data.state;
    let theme = &state.theme;
    let menu_open = state.ui.menu_on_screen(data.screen);
    let mut painter = Painter {
        pixmap,
        scale,
        fonts,
        icons,
    };
    painter.fill_rect(0.0, 0.0, width, height, theme.bar_bg());

    let mid_y = height / 2.0;

    let mut workspaces: Vec<&crate::model::Workspace> = state
        .workspaces
        .iter()
        .filter(|ws| {
            let occupied = ws.active_window_id.is_some();
            ws.is_focused || occupied || ws.is_urgent
        })
        .collect();
    workspaces.sort_by_key(|ws| ws.idx);

    let mut left_x = 0.0f32;
    if !workspaces.is_empty() {
        let mut wx = 0.0f32;
        let tile_y = mid_y - 10.0;
        for ws in &workspaces {
            let hovered = hover == Some(&HitKind::Workspace(ws.idx));
            let color = if ws.is_urgent {
                theme.error
            } else if ws.is_focused {
                theme.outline
            } else if hovered {
                theme.border_strong
            } else {
                Color::TRANSPARENT
            };
            painter.fill_rrect(
                wx,
                tile_y,
                20.0,
                20.0,
                theme.shape_small(),
                color,
            );
            let text_color = if ws.is_urgent || ws.is_focused {
                theme.bg
            } else if hovered {
                theme.fg
            } else {
                theme.muted2
            };
            painter.draw_text_centered(
                &ws.idx.to_string(),
                wx + 10.0,
                mid_y,
                11.0,
                text_color,
            );
            layout.hits.push(HitBox {
                kind: HitKind::Workspace(ws.idx),
                x: wx - 4.0,
                y: tile_y - 4.0,
                w: 28.0,
                h: 28.0,
            });
            wx += 20.0 + 4.0;
        }
        left_x = wx - 4.0;
    }

    if let Some(win) = state.focused_window() {
        if left_x > 0.0 {
            left_x += 8.0;
        }
        let app_id = win.app_id.as_str();
        if !app_id.is_empty() {
            let px = (16.0 * scale).round().max(1.0) as u32;
            if let Some(icon) = painter.icons.app_icon_pixmap(app_id, px) {
                let cx = left_x + 8.0;
                painter.draw_pixmap_centered(&icon, cx, mid_y, 16.0, 16.0);
            }
            left_x += 16.0 + 8.0;
        }
        let mut title = win.title.clone();
        if title.chars().count() > 40 {
            title = title.chars().take(39).collect::<String>() + "…";
        }
        painter.draw_text_elided(&title, left_x, mid_y, 12.0, theme.fg, 256.0);
    }

    let clock_text = data.clock_text;
    let clock_w = painter.text_width(clock_text, 12.0);
    let has_dot = state.notif_count > 0;
    let row_w = clock_w + if has_dot { 8.0 + 6.0 } else { 0.0 };
    let pill_w = row_w + 14.0;
    let pill_h = 22.0;
    let pill_x = (width - pill_w) / 2.0;
    let pill_y = (height - pill_h) / 2.0;
    let clock_hover = hover == Some(&HitKind::Clock);
    if clock_hover {
        painter.fill_rrect(
            pill_x,
            pill_y,
            pill_w,
            pill_h,
            theme.shape_full(),
            theme.fg,
        );
    }
    let content_x = pill_x + (pill_w - row_w) / 2.0;
    let clock_color = if clock_hover { theme.bg } else { theme.fg };
    let drawn_w = painter.draw_text_left(clock_text, content_x, mid_y, 12.0, clock_color);
    if has_dot {
        let dot_x = content_x + drawn_w + 8.0;
        let dot_y = mid_y - 3.0;
        painter.fill_rrect(dot_x, dot_y, 6.0, 6.0, theme.shape_full(), clock_color);
    }
    layout.hits.push(HitBox {
        kind: HitKind::Clock,
        x: pill_x,
        y: pill_y,
        w: pill_w,
        h: pill_h,
    });

    let language = state.language_label();
    let lang_w = painter.text_width(&language, 12.0);
    let audio_w = 18.0f32;
    let net_w = 18.0f32;
    let bat_icon = data.battery.icon();
    let bat_w = if bat_icon.is_some() { 18.0 } else { 0.0 };
    let bat_spacing = if bat_icon.is_some() { 8.0 } else { 0.0 };
    let qs_row_w = audio_w + 8.0 + net_w + bat_spacing + bat_w;
    let qs_w = qs_row_w + 14.0;
    let vis_w = if data.vis_visible {
        data.vis.display_width()
    } else {
        0.0
    };
    let mut tray_w = 0.0f32;
    if !data.tray.is_empty() {
        tray_w = data.tray.len() as f32 * 18.0 + (data.tray.len() as f32 - 1.0) * 8.0;
    }
    let mut right_items: Vec<(f32, u8)> = Vec::new();
    if data.vis_visible {
        right_items.push((vis_w, 0));
    }
    if !data.tray.is_empty() {
        right_items.push((tray_w, 1));
    }
    right_items.push((lang_w, 2));
    right_items.push((qs_w, 3));
    let mut total_w = 0.0f32;
    for (i, (w, _)) in right_items.iter().enumerate() {
        if i > 0 {
            total_w += 8.0;
        }
        total_w += *w;
    }
    let mut rx = width - total_w;
    for (idx, (item_w, kind)) in right_items.iter().enumerate() {
        if idx > 0 {
            rx += 8.0;
        }
        if *kind == 0 {
            draw_visualizer(
                &mut painter,
                data.vis,
                data.vis_levels,
                data.vis_wave,
                rx,
                0.0,
                *item_w,
                height,
                theme.fg,
            );
            layout.hits.push(HitBox {
                kind: HitKind::Visualizer,
                x: rx,
                y: 0.0,
                w: *item_w,
                h: height,
            });
        } else if *kind == 1 {
            let mut tx = rx;
            for entry in data.tray.iter() {
                if let Some(pix) = &entry.pixmap {
                    painter.draw_pixmap_centered(pix, tx + 9.0, mid_y, 16.0, 16.0);
                }
                layout.hits.push(HitBox {
                    kind: HitKind::Tray(entry.key.clone()),
                    x: tx,
                    y: 0.0,
                    w: 18.0,
                    h: height,
                });
                tx += 18.0 + 8.0;
            }
        } else if *kind == 2 {
            painter.draw_text_left(&language, rx, mid_y, 12.0, theme.fg);
            layout.hits.push(HitBox {
                kind: HitKind::Language,
                x: rx,
                y: 0.0,
                w: *item_w,
                h: height,
            });
        } else {
            let qs_hover = hover == Some(&HitKind::Quick) && !menu_open;
            let y = 4.0;
            let h = height - 8.0;
            if qs_hover {
                painter.fill_rrect(rx, y, *item_w, h, theme.shape_full(), theme.fg);
            }
            let row_x = rx + (*item_w - qs_row_w) / 2.0;
            let audio_color = if qs_hover { theme.bg } else { theme.fg };
            painter.draw_material_icon(
                data.audio.icon(),
                row_x + 9.0,
                mid_y,
                18.0,
                audio_color,
            );
            let net_color = if qs_hover {
                theme.bg
            } else if state.network_online() {
                theme.fg
            } else {
                theme.muted2
            };
            painter.draw_material_icon(
                state.network_icon(),
                row_x + 18.0 + 8.0 + 9.0,
                mid_y,
                18.0,
                net_color,
            );
            if let Some(icon) = bat_icon.clone() {
                painter.draw_material_icon(
                    &icon,
                    row_x + 18.0 + 8.0 + 18.0 + 8.0 + 9.0,
                    mid_y,
                    18.0,
                    audio_color,
                );
            }
            layout.hits.push(HitBox {
                kind: HitKind::Quick,
                x: rx,
                y: y,
                w: *item_w,
                h: h,
            });
        }
        rx += *item_w;
    }

    let _ = mid_y;
    (painter.pixmap, layout)
}

fn draw_visualizer(
    painter: &mut Painter<'_>,
    settings: &VisSettings,
    levels: &[f64],
    wave_history: &[f64],
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    color: Color,
) {
    match settings.mode {
        VisMode::Bars => {
            let bars = settings.bars.max(1) as usize;
            let thickness = settings.thickness.max(1) as f32;
            let cell_w = ((width - (bars as f32 - 1.0)) / bars as f32)
                .round()
                .max(1.0)
                .min(thickness);
            for i in 0..bars {
                let level = levels.get(i).copied().unwrap_or(0.0).clamp(0.0, 100.0);
                let bar_h = (height * (level as f32 / 100.0)).round().max(2.0).min(height);
                let bx = x + i as f32 * (cell_w + 1.0);
                painter.fill_rect(bx, y + height - bar_h, cell_w, bar_h, color);
            }
        }
        VisMode::Wave => {
            let n = wave_history.len();
            let count = 2usize.max(n.min(48));
            let start = n.saturating_sub(count);
            let mut pts = Vec::with_capacity(count);
            for j in 0..count {
                let px = x + (j as f32 / (count - 1) as f32) * width;
                let value = if start + j < n {
                    clamp_pct(wave_history[start + j].round() as i64) as f32
                } else {
                    0.0
                };
                let py = y + height - value / 100.0 * height;
                pts.push((px, py));
            }
            painter.stroke_polyline(&pts, settings.thickness.max(1) as f32, color);
        }
        VisMode::Oscilloscope => {
            let m = levels.len() / 2;
            let mut pts = Vec::with_capacity(m);
            for i in 0..m {
                let vx = clamp_pct(levels[2 * i].round() as i64) as f32;
                let vy = clamp_pct(levels[2 * i + 1].round() as i64) as f32;
                pts.push((
                    x + vx / 100.0 * width,
                    y + height - vy / 100.0 * height,
                ));
            }
            painter.stroke_polyline(&pts, settings.thickness.max(1) as f32, color);
        }
    }
}
