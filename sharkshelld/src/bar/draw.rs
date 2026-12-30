use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;

use tiny_skia::{
    BlendMode, FillRule, FilterQuality, GradientStop, LineCap, LineJoin, Mask, Paint, PathBuilder,
    Pixmap, PixmapMut, PixmapPaint, Point, RadialGradient, Rect, SpreadMode, Stroke, Transform,
};

use crate::bar::icons::{
    material_codepoint, material_icon_outlined, material_symbol_path, Fonts, IconCache,
};
use crate::bar::model::{
    AudioState, BatteryState, Color, DaemonState, Theme, VisMode, VisSettings,
};
use crate::bar::tray::MenuEntry;
use crate::gpu::{self, rrect_path, Command as GpuCommand};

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
    pub vis_rect: Option<(f32, f32, f32, f32)>,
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
    pub pixmap: Option<Rc<Pixmap>>,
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
    scene: Option<gpu::Scene>,
    offset_x: f32,
    offset_y: f32,
    clip_active: bool,
    clip_rect: Option<[f32; 4]>,
    clip_mask: Option<Mask>,
}

impl<'a> Painter<'a> {
    pub(crate) fn new(pixmap: Pixmap, scale: f32, fonts: &'a Fonts, icons: &'a mut IconCache) -> Self {
        Painter {
            pixmap,
            scale,
            fonts,
            icons,
            scene: gpu::new_scene(),
            offset_x: 0.0,
            offset_y: 0.0,
            clip_active: false,
            clip_rect: None,
            clip_mask: None,
        }
    }

    pub(crate) fn new_on_existing(
        pixmap: Pixmap,
        scale: f32,
        fonts: &'a Fonts,
        icons: &'a mut IconCache,
    ) -> Self {
        Painter {
            pixmap,
            scale,
            fonts,
            icons,
            scene: None,
            offset_x: 0.0,
            offset_y: 0.0,
            clip_active: false,
            clip_rect: None,
            clip_mask: None,
        }
    }

    pub(crate) fn set_offset_px(&mut self, x: f32, y: f32) {
        self.offset_x = x;
        self.offset_y = y;
    }

    pub(crate) fn clear_offset(&mut self) {
        self.offset_x = 0.0;
        self.offset_y = 0.0;
    }

    pub(crate) fn draw_cover_background(
        &mut self,
        source: &Rc<Pixmap>,
        pos_x: f32,
        pos_y: f32,
    ) {
        let pw = self.pixmap.width() as f32;
        let ph = self.pixmap.height() as f32;
        if pw <= 0.0 || ph <= 0.0 || source.width() == 0 || source.height() == 0 {
            return;
        }
        let (dx, dy, dw, dh) = crate::wallpaper_media::cover_geometry(
            pw,
            ph,
            source.width() as f32,
            source.height() as f32,
            pos_x,
            pos_y,
        );
        if let Some(scene) = self.scene.as_mut() {
            scene.commands.push(GpuCommand::Pixmap {
                x: dx,
                y: dy,
                w: dw,
                h: dh,
                pixmap: Rc::clone(source),
                opacity: 1.0,
                filter: gpu::Filter::Bilinear,
            });
            return;
        }
        let (w, h) = (self.pixmap.width(), self.pixmap.height());
        if let Some(mut canvas) = PixmapMut::from_bytes(self.pixmap.data_mut(), w, h) {
            crate::wallpaper_media::draw_pixmap_cover(&mut canvas, source, pos_x, pos_y, 1.0);
        }
    }

    pub(crate) fn draw_liquid_background(
        &mut self,
        frame: &crate::bar::lock::background::LiquidFrame,
    ) {
        let command = GpuCommand::Liquid {
            active: Rc::clone(&frame.active),
            previous: Rc::clone(&frame.previous),
            viewport: frame.viewport,
            ratios: frame.ratios,
            cosines: frame.cosines,
            sines: frame.sines,
            crossfade: frame.crossfade,
            background: frame.background,
            light: frame.light,
        };
        if let Some(scene) = self.scene.as_mut() {
            scene.commands.push(command);
            return;
        }
        let scene = gpu::Scene {
            commands: vec![command],
        };
        scene.render_cpu(&mut self.pixmap);
    }

    pub(crate) fn draw_background_image(&mut self, pixmap: &Rc<Pixmap>) {
        if pixmap.width() == 0 || pixmap.height() == 0 {
            return;
        }
        let pw = self.pixmap.width() as f32;
        let ph = self.pixmap.height() as f32;
        if let Some(scene) = self.scene.as_mut() {
            scene.commands.push(GpuCommand::Pixmap {
                x: 0.0,
                y: 0.0,
                w: pw,
                h: ph,
                pixmap: Rc::clone(pixmap),
                opacity: 1.0,
                filter: gpu::Filter::Bilinear,
            });
            return;
        }
        let (w, h) = (self.pixmap.width(), self.pixmap.height());
        let Some(mut canvas) = PixmapMut::from_bytes(self.pixmap.data_mut(), w, h) else {
            return;
        };
        let paint = PixmapPaint {
            quality: FilterQuality::Bilinear,
            opacity: 1.0,
            ..Default::default()
        };
        let sx = pw / pixmap.width() as f32;
        let sy = ph / pixmap.height() as f32;
        let source: &Pixmap = pixmap;
        canvas.draw_pixmap(
            0,
            0,
            source.as_ref(),
            &paint,
            Transform::from_row(sx, 0.0, 0.0, sy, 0.0, 0.0),
            None,
        );
    }

    pub(crate) fn set_clip_rounded(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        round_x: f32,
        round_y: f32,
        round_w: f32,
        round_h: f32,
        radius: f32,
    ) {
        self.set_clip_impl(
            x,
            y,
            w,
            h,
            Some((round_x, round_y, round_w, round_h, radius)),
        );
    }

    fn set_clip_impl(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        round: Option<(f32, f32, f32, f32, f32)>,
    ) {
        if self.clip_active || self.clip_rect.is_some() {
            self.clear_clip();
        }
        let x = x.round();
        let y = y.round();
        let w = w.round().max(1.0);
        let h = h.round().max(1.0);
        self.clip_rect = Some([x, y, x + w, y + h]);
        let (round_x, round_y, round_w, round_h, radius) = match round {
            Some((rx, ry, rw, rh, r)) if r > 0.0 && rw > 0.0 && rh > 0.0 => (
                rx.round(),
                ry.round(),
                rw.round().max(1.0),
                rh.round().max(1.0),
                r.max(0.0),
            ),
            _ => (0.0, 0.0, 0.0, 0.0, 0.0),
        };
        if let Some(scene) = self.scene.as_mut() {
            scene.commands.push(GpuCommand::ClipPush {
                x,
                y,
                w,
                h,
                round_x,
                round_y,
                round_w,
                round_h,
                round_radius: radius,
            });
            self.clip_active = true;
            return;
        }
        let Some(rect) = Rect::from_xywh(x, y, w, h) else {
            return;
        };
        let Some(mut mask) = Mask::new(self.pixmap.width(), self.pixmap.height()) else {
            return;
        };
        let path = PathBuilder::from_rect(rect);
        mask.fill_path(
            &path,
            FillRule::Winding,
            false,
            Transform::identity(),
        );
        if radius > 0.0 {
            if let Some(round_path) = rrect_path(round_x, round_y, round_w, round_h, radius) {
                mask.intersect_path(
                    &round_path,
                    FillRule::Winding,
                    true,
                    Transform::identity(),
                );
            }
        }
        self.clip_mask = Some(mask);
    }

    pub(crate) fn clear_clip(&mut self) {
        self.clip_rect = None;
        self.clip_mask = None;
        if !self.clip_active {
            return;
        }
        self.clip_active = false;
        if let Some(scene) = self.scene.as_mut() {
            scene.commands.push(GpuCommand::ClipPop);
        }
    }

    pub(crate) fn into_pixmap(mut self) -> Pixmap {
        let scene = self.scene.take();
        if let Some(scene) = scene {
            let scene = if self.clip_active {
                let mut scene = scene;
                scene.commands.push(GpuCommand::ClipPop);
                scene
            } else {
                scene
            };
            gpu::draw_scene(&scene, &mut self.pixmap);
        }
        self.pixmap
    }

    fn paint(&self, color: Color) -> Paint<'static> {
        let mut paint = Paint::default();
        paint.anti_alias = true;
        paint.set_color_rgba8(color.r, color.g, color.b, color.a);
        paint
    }

    fn fill_rect_px(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        if color.a == 0 || w <= 0.0 || h <= 0.0 {
            return;
        }
        if let Some(scene) = self.scene.as_mut() {
            scene.commands.push(GpuCommand::Rect {
                x,
                y,
                w,
                h,
                color: [color.r, color.g, color.b, color.a],
            });
            return;
        }
        let Some(rect) = Rect::from_xywh(x, y, w, h) else {
            return;
        };
        let paint = self.paint(color);
        self.pixmap.as_mut().fill_rect(
            rect,
            &paint,
            Transform::identity(),
            self.clip_mask.as_ref(),
        );
    }

    pub(crate) fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        if color.a == 0 || w <= 0.0 || h <= 0.0 {
            return;
        }
        let s = self.scale;
        let x = (x * s + self.offset_x).round();
        let y = (y * s + self.offset_y).round();
        let w = (w * s).round().max(1.0);
        let h = (h * s).round().max(1.0);
        self.fill_rect_px(x, y, w, h, color);
    }

    pub(crate) fn fill_rrect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: Color) {
        if color.a == 0 || w <= 0.0 || h <= 0.0 {
            return;
        }
        let s = self.scale;
        let x0 = (x * s + self.offset_x).round();
        let y0 = (y * s + self.offset_y).round();
        let x1 = ((x + w) * s + self.offset_x).round();
        let y1 = ((y + h) * s + self.offset_y).round();
        let x = x0;
        let y = y0;
        let w = (x1 - x0).max(1.0);
        let h = (y1 - y0).max(1.0);
        let r = (radius * s).round().max(0.0).min(w / 2.0).min(h / 2.0);
        if r <= 0.01 {
            self.fill_rect_px(x, y, w, h, color);
            return;
        }
        if let Some(scene) = self.scene.as_mut() {
            scene.commands.push(GpuCommand::RRect {
                x,
                y,
                w,
                h,
                radius: r,
                color: [color.r, color.g, color.b, color.a],
            });
            return;
        }
        let Some(path) = rrect_path(x, y, w, h, r) else { return };
        let paint = self.paint(color);
        self.pixmap.as_mut().fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            self.clip_mask.as_ref(),
        );
    }

    pub(crate) fn fill_circle_clipped(
        &mut self,
        clip_x: f32,
        clip_y: f32,
        clip_w: f32,
        clip_h: f32,
        clip_radius: f32,
        cx: f32,
        cy: f32,
        radius: f32,
        color: Color,
    ) {
        if color.a == 0 || radius <= 0.0 || clip_w <= 0.0 || clip_h <= 0.0 {
            return;
        }
        let s = self.scale;
        let x = (clip_x * s + self.offset_x).round();
        let y = (clip_y * s + self.offset_y).round();
        let w = (clip_w * s).round().max(1.0);
        let h = (clip_h * s).round().max(1.0);
        let r = (clip_radius * s).round().max(0.0).min(w / 2.0).min(h / 2.0);
        let circle_cx = cx * s + self.offset_x;
        let circle_cy = cy * s + self.offset_y;
        let circle_r = radius * s;
        if let Some(scene) = self.scene.as_mut() {
            scene.commands.push(GpuCommand::CircleClip {
                clip_x: x,
                clip_y: y,
                clip_w: w,
                clip_h: h,
                clip_radius: r,
                cx: circle_cx,
                cy: circle_cy,
                radius: circle_r,
                color: [color.r, color.g, color.b, color.a],
            });
            return;
        }
        let pw = self.pixmap.width() as i32;
        let ph = self.pixmap.height() as i32;
        let bx0 = (circle_cx - circle_r - 1.0).floor().max(x).max(0.0) as i32;
        let by0 = (circle_cy - circle_r - 1.0).floor().max(y).max(0.0) as i32;
        let bx1 = (circle_cx + circle_r + 1.0).ceil().min(x + w).min(pw as f32) as i32;
        let by1 = (circle_cy + circle_r + 1.0).ceil().min(y + h).min(ph as f32) as i32;
        if bx0 >= bx1 || by0 >= by1 {
            return;
        }
        let bw = (bx1 - bx0) as u32;
        let bh = (by1 - by0) as u32;
        let Some(mut tmp) = Pixmap::new(bw, bh) else { return };
        let ox = bx0 as f32;
        let oy = by0 as f32;
        let lx = x - ox;
        let ly = y - oy;
        let Some(clip_path) = rrect_path(lx, ly, w, h, r) else { return };
        let Some(mut mask) = Mask::new(bw, bh) else { return };
        mask.fill_path(&clip_path, FillRule::Winding, true, Transform::identity());
        let mut circle = PathBuilder::new();
        circle.push_circle(circle_cx - ox, circle_cy - oy, circle_r);
        let Some(circle_path) = circle.finish() else { return };
        let paint = self.paint(color);
        tmp.as_mut().fill_path(
            &circle_path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            Some(&mask),
        );
        let pw_full = self.pixmap.width();
        let ph_full = self.pixmap.height();
        let Some(mut canvas) = PixmapMut::from_bytes(self.pixmap.data_mut(), pw_full, ph_full) else {
            return;
        };
        let paint = PixmapPaint {
            quality: FilterQuality::Nearest,
            ..Default::default()
        };
        canvas.draw_pixmap(
            bx0,
            by0,
            tmp.as_ref(),
            &paint,
            Transform::identity(),
            self.clip_mask.as_ref(),
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn fill_ripple_circle_clipped(
        &mut self,
        clip_x: f32,
        clip_y: f32,
        clip_w: f32,
        clip_h: f32,
        clip_radius: f32,
        cx: f32,
        cy: f32,
        radius: f32,
        end_radius: f32,
        color: Color,
    ) {
        if color.a == 0
            || radius <= 0.0
            || end_radius <= 0.0
            || clip_w <= 0.0
            || clip_h <= 0.0
        {
            return;
        }
        let s = self.scale;
        let x = (clip_x * s + self.offset_x).round();
        let y = (clip_y * s + self.offset_y).round();
        let w = (clip_w * s).round().max(1.0);
        let h = (clip_h * s).round().max(1.0);
        let r = (clip_radius * s).round().max(0.0).min(w / 2.0).min(h / 2.0);
        let circle_cx = cx * s + self.offset_x;
        let circle_cy = cy * s + self.offset_y;
        let circle_r = radius * s;
        let end_r = (end_radius * s).max(circle_r.max(0.001));
        let pw = self.pixmap.width() as i32;
        let ph = self.pixmap.height() as i32;
        let bx0 = (circle_cx - circle_r - 1.0).floor().max(x).max(0.0) as i32;
        let by0 = (circle_cy - circle_r - 1.0).floor().max(y).max(0.0) as i32;
        let bx1 = (circle_cx + circle_r + 1.0)
            .ceil()
            .min(x + w)
            .min(pw as f32) as i32;
        let by1 = (circle_cy + circle_r + 1.0)
            .ceil()
            .min(y + h)
            .min(ph as f32) as i32;
        if bx0 >= bx1 || by0 >= by1 {
            return;
        }
        let bw = (bx1 - bx0) as u32;
        let bh = (by1 - by0) as u32;
        let Some(mut tmp) = Pixmap::new(bw, bh) else {
            return;
        };
        let ox = bx0 as f32;
        let oy = by0 as f32;
        let lx = x - ox;
        let ly = y - oy;
        let Some(clip_path) = rrect_path(lx, ly, w, h, r) else {
            return;
        };
        let Some(mut mask) = Mask::new(bw, bh) else {
            return;
        };
        mask.fill_path(&clip_path, FillRule::Winding, true, Transform::identity());
        let mut circle = PathBuilder::new();
        circle.push_circle(circle_cx - ox, circle_cy - oy, circle_r);
        let Some(circle_path) = circle.finish() else {
            return;
        };
        let peak = tiny_skia::Color::from_rgba8(color.r, color.g, color.b, color.a);
        let edge_alpha = ((circle_r / end_r - 0.9) / 0.1).clamp(0.0, 1.0);
        let edge = tiny_skia::Color::from_rgba8(
            color.r,
            color.g,
            color.b,
            (color.a as f32 * edge_alpha).round().clamp(0.0, 255.0) as u8,
        );
        let inner_stop = (1.0 - 0.2 * end_r / circle_r).clamp(0.01, 0.99);
        let stops = vec![
            GradientStop::new(0.0, peak),
            GradientStop::new(inner_stop, peak),
            GradientStop::new(1.0, edge),
        ];
        let Some(shader) = RadialGradient::new(
            Point::from_xy(circle_cx - ox, circle_cy - oy),
            Point::from_xy(circle_cx - ox, circle_cy - oy),
            circle_r,
            stops,
            SpreadMode::Pad,
            Transform::identity(),
        ) else {
            return;
        };
        let mut paint = Paint::default();
        paint.anti_alias = true;
        paint.shader = shader;
        tmp.as_mut().fill_path(
            &circle_path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            Some(&mask),
        );
        if let Some(scene) = self.scene.as_mut() {
            scene.commands.push(GpuCommand::Pixmap {
                x: ox,
                y: oy,
                w: bw as f32,
                h: bh as f32,
                pixmap: Rc::new(tmp),
                opacity: 1.0,
                filter: gpu::Filter::Nearest,
            });
            return;
        }
        let pw_full = self.pixmap.width();
        let ph_full = self.pixmap.height();
        let Some(mut canvas) = PixmapMut::from_bytes(self.pixmap.data_mut(), pw_full, ph_full) else {
            return;
        };
        let paint = PixmapPaint {
            quality: FilterQuality::Nearest,
            ..Default::default()
        };
        canvas.draw_pixmap(
            bx0,
            by0,
            tmp.as_ref(),
            &paint,
            Transform::identity(),
            self.clip_mask.as_ref(),
        );
    }

    fn text_font(&self) -> Option<&'a fontdue::Font> {
        self.fonts.text.as_ref()
    }

    fn material_font(&self) -> Option<&'a fontdue::Font> {
        self.fonts.material.as_ref()
    }

    fn material_outlined_font(&self) -> Option<&'a fontdue::Font> {
        self.fonts.material_outlined.as_ref()
    }

    pub(crate) fn text_width(&self, text: &str, size: f32) -> f32 {
        if self.text_font().is_none() {
            return 0.0;
        }
        let px = size * self.scale;
        let mut width = 0.0;
        for ch in text.chars() {
            if let Some(glyph) = self.fonts.glyph(false, ch, px) {
                width += glyph.advance;
            }
        }
        width / self.scale
    }

    fn char_width(&self, ch: char, size: f32) -> f32 {
        let px = size * self.scale;
        self.fonts
            .glyph(false, ch, px)
            .map(|glyph| glyph.advance / self.scale)
            .unwrap_or(0.0)
    }

    pub(crate) fn truncate_elided(&self, text: &str, size: f32, max_width: f32) -> String {
        let ellipsis_w = self.char_width('…', size);
        let mut out = String::with_capacity(text.len());
        if max_width >= ellipsis_w {
            let mut width = 0.0;
            for ch in text.chars() {
                let cw = self.char_width(ch, size);
                if width + cw + ellipsis_w > max_width {
                    break;
                }
                width += cw;
                out.push(ch);
            }
        }
        out.push('…');
        out
    }

    fn line_metrics(font: &fontdue::Font, px: f32) -> (f32, f32) {
        font.horizontal_line_metrics(px)
            .map(|m| (m.ascent, m.descent))
            .unwrap_or((px * 0.8, -px * 0.2))
    }

    fn blend_glyph(&mut self, metrics: fontdue::Metrics, bitmap: &Rc<[u8]>, gx: i32, gy: i32, color: Color) {
        if color.a == 0 || metrics.width == 0 || metrics.height == 0 {
            return;
        }
        if let Some(scene) = self.scene.as_mut() {
            scene.commands.push(GpuCommand::Glyph {
                x: gx,
                y: gy,
                w: metrics.width as u32,
                h: metrics.height as u32,
                data: Rc::clone(bitmap),
                color: [color.r, color.g, color.b, color.a],
            });
            return;
        }
        let bitmap = &bitmap[..];
        let pw = self.pixmap.width() as i32;
        let ph = self.pixmap.height() as i32;
        let (clip_x0, clip_y0, clip_x1, clip_y1) = match self.clip_rect {
            Some(c) => (
                c[0].ceil() as i32,
                c[1].ceil() as i32,
                c[2].ceil() as i32,
                c[3].ceil() as i32,
            ),
            None => (0, 0, pw, ph),
        };
        let mask_data = self.clip_mask.as_ref().map(|mask| mask.data());
        let data = self.pixmap.data_mut();
        let cr = color.r as u32;
        let cg = color.g as u32;
        let cb = color.b as u32;
        let ca = color.a as u32;
        for row in 0..metrics.height {
            let py = gy + row as i32;
            if py < clip_y0 || py >= clip_y1 {
                continue;
            }
            let src_row = &bitmap[row * metrics.width..(row + 1) * metrics.width];
            for col in 0..metrics.width {
                let px = gx + col as i32;
                if px < clip_x0 || px >= clip_x1 {
                    continue;
                }
                let mut cov = src_row[col] as u32;
                if cov == 0 {
                    continue;
                }
                if let Some(mask_data) = mask_data {
                    let index = py as usize * pw as usize + px as usize;
                    let masked = mask_data.get(index).copied().unwrap_or(0) as u32;
                    cov = (cov * masked + 127) / 255;
                    if cov == 0 {
                        continue;
                    }
                }
                let sa = (ca * cov + 127) / 255;
                if sa == 0 {
                    continue;
                }
                let inv = 255 - sa;
                let idx = ((py * pw + px) * 4) as usize;
                let dr = data[idx] as u32;
                let dg = data[idx + 1] as u32;
                let db = data[idx + 2] as u32;
                let da = data[idx + 3] as u32;
                data[idx] = ((cr * sa + dr * inv + 127) / 255) as u8;
                data[idx + 1] = ((cg * sa + dg * inv + 127) / 255) as u8;
                data[idx + 2] = ((cb * sa + db * inv + 127) / 255) as u8;
                data[idx + 3] = (sa + (da * inv + 127) / 255) as u8;
            }
        }
    }

    pub(crate) fn draw_text_baseline(
        &mut self,
        text: &str,
        x: f32,
        baseline_y: f32,
        size: f32,
        color: Color,
    ) -> f32 {
        let Some(font) = self.text_font() else {
            return 0.0;
        };
        if text.is_empty() || color.a == 0 {
            return 0.0;
        }
        let _ = font;
        let px = size * self.scale;
        let baseline = (baseline_y * self.scale + self.offset_y).round();
        let start_x = x * self.scale + self.offset_x;
        let mut cursor = start_x;
        for ch in text.chars() {
            let Some(glyph) = self.fonts.glyph(false, ch, px) else {
                continue;
            };
            let metrics = glyph.metrics;
            let gx = (cursor + metrics.xmin as f32).round() as i32;
            let gy = (baseline - (metrics.ymin as f32 + metrics.height as f32)).round() as i32;
            self.blend_glyph(metrics, &glyph.bitmap, gx, gy, color);
            cursor += glyph.advance;
        }
        (cursor - start_x) / self.scale
    }

    pub(crate) fn draw_text_left(&mut self, text: &str, x: f32, mid_y: f32, size: f32, color: Color) -> f32 {
        let Some(font) = self.text_font() else {
            return 0.0;
        };
        if text.is_empty() || color.a == 0 {
            return 0.0;
        }
        let px = size * self.scale;
        let (ascent, descent) = Self::line_metrics(font, px);
        let baseline =
            (mid_y * self.scale + self.offset_y + (ascent + descent) / 2.0).round();
        let start_x = x * self.scale + self.offset_x;
        let mut cursor = start_x;
        for ch in text.chars() {
            let Some(glyph) = self.fonts.glyph(false, ch, px) else {
                continue;
            };
            let metrics = glyph.metrics;
            let gx = (cursor + metrics.xmin as f32).round() as i32;
            let gy = (baseline - (metrics.ymin as f32 + metrics.height as f32)).round() as i32;
            self.blend_glyph(metrics, &glyph.bitmap, gx, gy, color);
            cursor += glyph.advance;
        }
        (cursor - start_x) / self.scale
    }

    pub(crate) fn draw_text_centered(&mut self, text: &str, center_x: f32, mid_y: f32, size: f32, color: Color) {
        let w = self.text_width(text, size);
        self.draw_text_left(text, center_x - w / 2.0, mid_y, size, color);
    }

    pub(crate) fn draw_text_elided(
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
        let out = self.truncate_elided(text, size, max_width);
        self.draw_text_left(&out, x, mid_y, size, color)
    }

    fn draw_glyph_centered(
        &mut self,
        ch: char,
        cx: f32,
        cy: f32,
        size: f32,
        color: Color,
        outlined: bool,
        fixed_left: Option<f32>,
    ) -> bool {
        let font = if outlined {
            self.material_outlined_font()
        } else {
            self.material_font()
        };
        let Some(font) = font else {
            return false;
        };
        let px = (size * self.scale).round().max(1.0);
        let glyph = if outlined {
            self.fonts.glyph_outlined(ch, px)
        } else {
            self.fonts.glyph(true, ch, px)
        };
        let Some(glyph) = glyph else {
            return false;
        };
        let metrics = glyph.metrics;
        if metrics.width == 0 || metrics.height == 0 {
            return false;
        }
        let (ascent, descent) = Self::line_metrics(font, px);
        let baseline =
            (cy * self.scale + self.offset_y + (ascent + descent) / 2.0).round();
        let left = match fixed_left {
            Some(left) => (left * self.scale + self.offset_x).round(),
            None => (cx * self.scale + self.offset_x - metrics.width as f32 / 2.0).round(),
        };
        let top = (baseline - (metrics.ymin as f32 + metrics.height as f32)).round();
        self.blend_glyph(
            metrics,
            &glyph.bitmap,
            left as i32,
            top as i32,
            color,
        );
        true
    }

    pub(crate) fn draw_material_icon(&mut self, name: &str, cx: f32, cy: f32, size: f32, color: Color) {
        if material_symbol_path(name).is_some() {
            let px = (size * self.scale).round().max(1.0) as u32;
            if let Some(pix) = self.icons.symbol_pixmap(name, px, color) {
                self.draw_pixmap_centered(&pix, cx, cy, size, size);
            }
            return;
        }
        if let Some(cp) = material_codepoint(name) {
            if let Some(ch) = char::from_u32(cp) {
                let fixed_left = matches!(
                    name,
                    "audio-volume-low"
                        | "audio-volume-medium"
                        | "audio-volume-high"
                        | "audio-volume-muted"
                )
                .then(|| cx - size * 0.3);
                if self.draw_glyph_centered(
                    ch,
                    cx,
                    cy,
                    size,
                    color,
                    material_icon_outlined(name),
                    fixed_left,
                ) {
                    return;
                }
            }
        }
        let px = (size * self.scale).round().max(1.0) as u32;
        if let Some(pix) = self.icons.themed_pixmap(name, px) {
            self.draw_pixmap_centered(&pix, cx, cy, size, size);
        }
    }

    pub(crate) fn draw_battery_indicator(
        &mut self,
        x: f32,
        cy: f32,
        percent: i32,
        color: Color,
    ) {
        let fonts = self.fonts;
        let scale = self.scale;
        let icons = &mut *self.icons;
        let pix = battery_pixmap(fonts, icons, percent, color, scale);
        let top = cy - BATTERY_HEIGHT / 2.0;
        self.draw_pixmap_at(&Rc::new(pix), x, top);
    }

    pub(crate) fn draw_material_icon_rotated(
        &mut self,
        name: &str,
        cx: f32,
        cy: f32,
        size: f32,
        color: Color,
        degrees: f32,
    ) {
        if degrees.abs() < 0.01 {
            self.draw_material_icon(name, cx, cy, size, color);
            return;
        }
        let px = (size * self.scale).round().max(1.0) as u32;
        let Some(mut base) = Pixmap::new(px, px) else {
            return;
        };
        {
            let mut sub = Painter::new_on_existing(
                base,
                self.scale,
                self.fonts,
                &mut *self.icons,
            );
            sub.draw_material_icon(name, size / 2.0, size / 2.0, size, color);
            base = sub.into_pixmap();
        }
        let Some(mut rotated) = Pixmap::new(px, px) else {
            return;
        };
        let transform = Transform::from_rotate_at(degrees, px as f32 / 2.0, px as f32 / 2.0);
        let paint = PixmapPaint {
            quality: FilterQuality::Bicubic,
            ..Default::default()
        };
        rotated.as_mut().draw_pixmap(0, 0, base.as_ref(), &paint, transform, None);
        let rc = Rc::new(rotated);
        self.draw_pixmap_centered(&rc, cx, cy, size, size);
    }

    pub(crate) fn draw_pixmap_centered(&mut self, pix: &Rc<Pixmap>, cx: f32, cy: f32, w: f32, h: f32) {
        let s = self.scale;
        let dw = (w * s).round().max(1.0) as i32;
        let dh = (h * s).round().max(1.0) as i32;
        let x = (cx * s + self.offset_x - dw as f32 / 2.0).round();
        let y = (cy * s + self.offset_y - dh as f32 / 2.0).round();
        let pw = pix.width() as f32;
        let ph = pix.height() as f32;
        if pw <= 0.0 || ph <= 0.0 {
            return;
        }
        let k = (dw as f32 / pw).min(dh as f32 / ph);
        let ox = x + ((dw as f32 - pw * k) / 2.0).round();
        let oy = y + ((dh as f32 - ph * k) / 2.0).round();
        let exact = (pw - dw as f32).abs() <= 0.001 && (ph - dh as f32).abs() <= 0.001;
        if let Some(scene) = self.scene.as_mut() {
            scene.commands.push(GpuCommand::Pixmap {
                x: ox,
                y: oy,
                w: pw * k,
                h: ph * k,
                pixmap: Rc::clone(pix),
                opacity: 1.0,
                filter: if exact {
                    gpu::Filter::Nearest
                } else {
                    gpu::Filter::Bilinear
                },
            });
            return;
        }
        let paint = PixmapPaint {
            quality: if exact {
                FilterQuality::Nearest
            } else {
                FilterQuality::Bicubic
            },
            ..Default::default()
        };
        let (w0, h0) = (self.pixmap.width(), self.pixmap.height());
        let mut canvas = PixmapMut::from_bytes(self.pixmap.data_mut(), w0, h0).unwrap();
        let source: &Pixmap = pix;
        canvas.draw_pixmap(
            0,
            0,
            source.as_ref(),
            &paint,
            Transform::from_row(k, 0.0, 0.0, k, ox, oy),
            self.clip_mask.as_ref(),
        );
    }

    pub(crate) fn draw_pixmap_at(&mut self, pix: &Rc<Pixmap>, x: f32, y: f32) {
        self.draw_pixmap_at_opacity(pix, x, y, 1.0);
    }

    pub(crate) fn draw_pixmap_at_opacity(
        &mut self,
        pix: &Rc<Pixmap>,
        x: f32,
        y: f32,
        opacity: f32,
    ) {
        if opacity <= 0.0 {
            return;
        }
        let opacity = opacity.clamp(0.0, 1.0);
        let px = (x * self.scale + self.offset_x).round();
        let py = (y * self.scale + self.offset_y).round();
        let src_w = pix.width();
        let src_h = pix.height();
        if src_w == 0 || src_h == 0 {
            return;
        }
        if let Some(scene) = self.scene.as_mut() {
            scene.commands.push(GpuCommand::Pixmap {
                x: px,
                y: py,
                w: src_w as f32,
                h: src_h as f32,
                pixmap: Rc::clone(pix),
                opacity,
                filter: gpu::Filter::Nearest,
            });
            return;
        }
        let (w0, h0) = (self.pixmap.width(), self.pixmap.height());
        let Some(mut canvas) = PixmapMut::from_bytes(self.pixmap.data_mut(), w0, h0) else {
            return;
        };
        let paint = PixmapPaint {
            quality: tiny_skia::FilterQuality::Nearest,
            opacity,
            ..Default::default()
        };
        let source: &Pixmap = pix;
        canvas.draw_pixmap(
            px.round() as i32,
            py.round() as i32,
            source.as_ref(),
            &paint,
            Transform::identity(),
            self.clip_mask.as_ref(),
        );
    }

    pub(crate) fn stroke_rrect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, width: f32, color: Color) {
        if color.a == 0 || w <= 0.0 || h <= 0.0 || width <= 0.0 {
            return;
        }
        let s = self.scale;
        let x0 = (x * s + self.offset_x).round();
        let y0 = (y * s + self.offset_y).round();
        let x1 = ((x + w) * s + self.offset_x).round();
        let y1 = ((y + h) * s + self.offset_y).round();
        let x = x0;
        let y = y0;
        let w = (x1 - x0).max(1.0);
        let h = (y1 - y0).max(1.0);
        let width = (width * s).round().max(1.0);
        if width >= w || width >= h {
            return;
        }
        let radius = (radius * s).round().max(0.0).min(w / 2.0).min(h / 2.0);
        if let Some(scene) = self.scene.as_mut() {
            scene.commands.push(GpuCommand::RRectStroke {
                x,
                y,
                w,
                h,
                radius,
                width,
                color: [color.r, color.g, color.b, color.a],
            });
            return;
        }
        let inset = width / 2.0;
        let (x, y, w, h) = (x + inset, y + inset, w - width, h - width);
        let r = (radius - inset).max(0.0).min(w / 2.0).min(h / 2.0);
        let Some(path) = rrect_path(x, y, w, h, r) else { return };
        let paint = self.paint(color);
        let stroke = Stroke { width, ..Default::default() };
        self.pixmap.as_mut().stroke_path(
            &path,
            &paint,
            &stroke,
            Transform::identity(),
            self.clip_mask.as_ref(),
        );
    }

    pub(crate) fn stroke_rect(&mut self, x: f32, y: f32, w: f32, h: f32, width: f32, color: Color) {
        self.stroke_rrect(x, y, w, h, 0.0, width, color);
    }

    pub(crate) fn stroke_arc(
        &mut self,
        cx: f32,
        cy: f32,
        radius: f32,
        start: f32,
        sweep: f32,
        width: f32,
        color: Color,
    ) {
        if radius <= 0.0 || sweep.abs() < 0.0001 || width <= 0.0 || color.a == 0 {
            return;
        }
        let steps = ((sweep.abs() / std::f32::consts::TAU) * 96.0)
            .ceil()
            .max(2.0) as usize;
        let mut points = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let a = start + sweep * (i as f32 / steps as f32);
            points.push((cx + radius * a.cos(), cy + radius * a.sin()));
        }
        self.stroke_polyline(&points, width, color);
    }

    pub(crate) fn wrap_text_lines(&self, text: &str, size: f32, max_width: f32) -> Vec<String> {
        if text.is_empty() || max_width <= 0.0 {
            return Vec::new();
        }
        let mut lines = Vec::new();
        for para in text.split('\n') {
            let mut current = String::new();
            for word in para.split_whitespace() {
                if current.is_empty() {
                    current.push_str(word);
                    continue;
                }
                let candidate = format!("{} {}", current, word);
                if self.text_width(&candidate, size) <= max_width {
                    current = candidate;
                } else {
                    lines.push(std::mem::take(&mut current));
                    current.push_str(word);
                }
            }
            lines.push(current);
        }
        while lines.len() > 1 && lines.last().map_or(false, |line| line.is_empty()) {
            lines.pop();
        }
        if lines.len() == 1 && lines[0].is_empty() {
            lines.clear();
        }
        lines
    }

    pub(crate) fn draw_text_wrapped(
        &mut self,
        text: &str,
        x: f32,
        top_y: f32,
        max_width: f32,
        line_height: f32,
        size: f32,
        color: Color,
        max_lines: usize,
    ) -> f32 {
        if text.is_empty() || max_width <= 0.0 || max_lines == 0 || color.a == 0 {
            return 0.0;
        }
        let lines = self.wrap_text_lines(text, size, max_width);
        let total = lines.len();
        let count = total.min(max_lines);
        for (index, line) in lines.iter().take(count).enumerate() {
            let mid_y = top_y + line_height * (index as f32 + 0.5);
            if index + 1 == count && total > max_lines {
                self.draw_text_elided(line, x, mid_y, size, color, max_width);
            } else {
                self.draw_text_left(line, x, mid_y, size, color);
            }
        }
        line_height * count as f32
    }

    pub(crate) fn draw_pixmap_rect(
        &mut self,
        pix: &Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        cover: bool,
    ) {
        self.draw_pixmap_transformed(pix, x, y, w, h, radius, 0.0, cover, 1.0);
    }

    pub(crate) fn draw_pixmap_rect_opacity(
        &mut self,
        pix: &Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        cover: bool,
        opacity: f32,
    ) {
        self.draw_pixmap_transformed(pix, x, y, w, h, radius, 0.0, cover, opacity);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_pixmap_transformed(
        &mut self,
        pix: &Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        rotation_deg: f32,
        cover: bool,
        opacity: f32,
    ) {
        if pix.width() == 0 || pix.height() == 0 || w <= 0.0 || h <= 0.0 {
            return;
        }
        let s = self.scale;
        let dw = (w * s).round().max(1.0);
        let dh = (h * s).round().max(1.0);
        let Some(mut tmp) = Pixmap::new(dw as u32, dh as u32) else {
            return;
        };
        let sw = pix.width() as f32;
        let sh = pix.height() as f32;
        let sx = dw / sw;
        let sy = dh / sh;
        let k = if cover { sx.max(sy) } else { sx.min(sy) };
        let ox = (dw - sw * k) / 2.0;
        let oy = (dh - sh * k) / 2.0;
        let mask = if radius > 0.0 {
            let r = (radius * s).round().max(0.0).min(dw / 2.0).min(dh / 2.0);
            let path = rrect_path(0.0, 0.0, dw, dh, r);
            let mut mask = Mask::new(dw as u32, dh as u32);
            if let (Some(path), Some(mask_ref)) = (path, mask.as_mut()) {
                mask_ref.fill_path(&path, FillRule::Winding, true, Transform::identity());
            }
            mask
        } else {
            None
        };
        let mut transform = Transform::from_row(k, 0.0, 0.0, k, ox, oy);
        if rotation_deg != 0.0 {
            transform = transform.post_rotate_at(rotation_deg, dw / 2.0, dh / 2.0);
        }
        let paint = PixmapPaint {
            quality: FilterQuality::Bicubic,
            ..Default::default()
        };
        tmp.as_mut().draw_pixmap(
            0,
            0,
            pix.as_ref(),
            &paint,
            transform,
            mask.as_ref(),
        );
        let rendered = Rc::new(tmp);
        self.draw_pixmap_at_opacity(&rendered, x, y, opacity);
    }

    pub(crate) fn stroke_polyline(&mut self, points: &[(f32, f32)], width: f32, color: Color) {
        self.stroke_polyline_caps(points, width, color, true);
    }

    pub(crate) fn stroke_polyline_caps(
        &mut self,
        points: &[(f32, f32)],
        width: f32,
        color: Color,
        round_cap: bool,
    ) {
        if points.len() < 2 || color.a == 0 {
            return;
        }
        let s = self.scale;
        let width = (width * s).round().max(1.0);
        let half = width / 2.0;
        let snapped: Vec<(f32, f32)> = points
            .iter()
            .map(|&(px, py)| {
                (
                    (px * s + self.offset_x - half).round() + half,
                    (py * s + self.offset_y - half).round() + half,
                )
            })
            .collect();
        if let Some(scene) = self.scene.as_mut() {
            for pair in snapped.windows(2) {
                scene.commands.push(GpuCommand::Segment {
                    ax: pair[0].0,
                    ay: pair[0].1,
                    bx: pair[1].0,
                    by: pair[1].1,
                    width,
                    color: [color.r, color.g, color.b, color.a],
                    round_cap,
                });
            }
            return;
        }
        let mut pb = PathBuilder::new();
        pb.move_to(snapped[0].0, snapped[0].1);
        for &(px, py) in &snapped[1..] {
            pb.line_to(px, py);
        }
        let Some(path) = pb.finish() else { return };
        let paint = self.paint(color);
        let stroke = Stroke {
            width,
            line_cap: if round_cap { LineCap::Round } else { LineCap::Square },
            line_join: LineJoin::Round,
            ..Default::default()
        };
        self.pixmap.as_mut().stroke_path(
            &path,
            &paint,
            &stroke,
            Transform::identity(),
            self.clip_mask.as_ref(),
        );
    }
}

const BATTERY_HEIGHT: f32 = 16.0;
const BATTERY_UNIT: f32 = BATTERY_HEIGHT / 14.0;
const BATTERY_WIDTH: f32 = 24.0 * BATTERY_UNIT;
const BATTERY_VIEW_W: f32 = 24.0;
const BATTERY_VIEW_H: f32 = 14.0;
const BATTERY_STROKE: f32 = 1.5;
const BATTERY_FILL_LEFT: f32 = 3.5;
const BATTERY_FILL_RIGHT: f32 = 1.5;
const BATTERY_TEXT_SIZE: f32 = 10.0 * BATTERY_UNIT;
const BATTERY_TEXT_CENTER_X: f32 = 13.0 * BATTERY_UNIT;
const BATTERY_TEXT_BASELINE_Y: f32 = 10.5 * BATTERY_UNIT;

fn battery_tone(theme: &Theme, battery: &BatteryState, fallback: Color) -> Color {
    if battery.status.eq_ignore_ascii_case("Charging") {
        return theme.primary;
    }
    if battery.percent <= 20 && !battery.status.eq_ignore_ascii_case("Full") {
        return theme.error;
    }
    fallback
}

fn battery_bg_color(color: Color) -> Color {
    let luma = 0.2126 * color.r as f32 + 0.7152 * color.g as f32 + 0.0722 * color.b as f32;
    if luma > 127.5 {
        Color::rgba(0, 0, 0, (0.18f32 * 255.0).round() as u8)
    } else {
        Color::rgba(255, 255, 255, (0.22f32 * 255.0).round() as u8)
    }
}

fn battery_paint(color: Color) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color_rgba8(color.r, color.g, color.b, color.a);
    paint
}

fn battery_frame_path(ts: Transform) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    pb.move_to(2.75, 3.0);
    pb.cubic_to(2.75, 1.757, 3.757, 0.75, 5.0, 0.75);
    pb.line_to(20.0, 0.75);
    pb.cubic_to(21.795, 0.75, 23.25, 2.205, 23.25, 4.0);
    pb.line_to(23.25, 10.0);
    pb.cubic_to(23.25, 11.795, 21.795, 13.25, 20.0, 13.25);
    pb.line_to(5.0, 13.25);
    pb.cubic_to(3.757, 13.25, 2.75, 12.243, 2.75, 11.0);
    pb.line_to(2.75, 3.0);
    pb.close();
    pb.finish()?.transform(ts)
}

fn battery_cap_path(ts: Transform) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    pb.move_to(0.0, 4.0);
    pb.cubic_to(0.0, 3.448, 0.448, 3.0, 1.0, 3.0);
    pb.line_to(1.5, 3.0);
    pb.line_to(1.5, 11.0);
    pb.line_to(1.0, 11.0);
    pb.cubic_to(0.448, 11.0, 0.0, 10.552, 0.0, 10.0);
    pb.line_to(0.0, 4.0);
    pb.close();
    pb.finish()?.transform(ts)
}

fn battery_fill_layer(
    pw: u32,
    ph: u32,
    pct: i32,
    frame: &tiny_skia::Path,
    scale_x: f32,
) -> Option<Pixmap> {
    let mut layer = Pixmap::new(pw, ph)?;
    layer.fill(tiny_skia::Color::TRANSPARENT);
    if pct <= 0 {
        return Some(layer);
    }
    let left = BATTERY_FILL_LEFT * scale_x;
    let right = BATTERY_FILL_RIGHT * scale_x;
    let fill_w = (BATTERY_VIEW_W * scale_x - left - right).max(0.0);
    let fill_h = ph as f32;
    let start = if pct >= 100 {
        0.0
    } else {
        (fill_w * (1.0 - pct as f32 / 100.0)).floor()
    };
    let start_x = left + start;
    let mut mask = Mask::new(pw, ph)?;
    mask.fill_path(frame, FillRule::Winding, true, Transform::identity());
    if start_x < left + fill_w {
        let rect = Rect::from_ltrb(start_x, 0.0, left + fill_w, fill_h)?;
        let paint = battery_paint(Color::rgba(255, 255, 255, 255));
        layer
            .as_mut()
            .fill_rect(rect, &paint, Transform::identity(), Some(&mask));
    }
    let clear = Paint {
        blend_mode: BlendMode::Clear,
        anti_alias: true,
        ..Default::default()
    };
    let stroke = Stroke {
        width: BATTERY_STROKE * scale_x,
        ..Default::default()
    };
    layer
        .as_mut()
        .stroke_path(frame, &clear, &stroke, Transform::identity(), None);
    Some(layer)
}

fn battery_pixmap(
    fonts: &Fonts,
    icons: &mut IconCache,
    percent: i32,
    color: Color,
    scale: f32,
) -> Pixmap {
    let s = scale.max(0.01);
    let pw = (BATTERY_WIDTH * s).round().max(1.0) as u32;
    let ph = (BATTERY_HEIGHT * s).round().max(1.0) as u32;
    let mut pix = Pixmap::new(pw, ph)
        .unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
    pix.fill(tiny_skia::Color::TRANSPARENT);
    let pct = percent.clamp(0, 100);
    let scale_x = pw as f32 / BATTERY_VIEW_W;
    let scale_y = ph as f32 / BATTERY_VIEW_H;
    let ts = Transform::from_row(scale_x, 0.0, 0.0, scale_y, 0.0, 0.0);
    let Some(frame) = battery_frame_path(ts) else {
        return pix;
    };
    let Some(cap) = battery_cap_path(ts) else {
        return pix;
    };
    let frame_paint = battery_paint(color);
    let bg_paint = battery_paint(battery_bg_color(color));
    let mut target = pix.as_mut();
    target.fill_path(
        &frame,
        &bg_paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    target.fill_path(
        &cap,
        &frame_paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    let frame_stroke = Stroke {
        width: BATTERY_STROKE * scale_x,
        ..Default::default()
    };
    target.stroke_path(
        &frame,
        &frame_paint,
        &frame_stroke,
        Transform::identity(),
        None,
    );
    let fill_layer = battery_fill_layer(pw, ph, pct, &frame, scale_x)
        .unwrap_or_else(|| Pixmap::new(pw, ph).unwrap());
    let ca = color.a as u32;
    {
        let fdata = fill_layer.data();
        let data = pix.data_mut();
        let width = pw as i32;
        for y in 0..ph as i32 {
            for x in 0..width {
                let idx = ((y as usize * pw as usize) + x as usize) * 4;
                let cov = fdata[idx + 3] as u32;
                if cov == 0 {
                    continue;
                }
                let sa = (ca * cov + 127) / 255;
                if sa == 0 {
                    continue;
                }
                let inv = 255 - sa;
                data[idx] =
                    ((color.r as u32 * sa + data[idx] as u32 * inv + 127) / 255) as u8;
                data[idx + 1] =
                    ((color.g as u32 * sa + data[idx + 1] as u32 * inv + 127) / 255) as u8;
                data[idx + 2] =
                    ((color.b as u32 * sa + data[idx + 2] as u32 * inv + 127) / 255) as u8;
                data[idx + 3] =
                    (sa + (data[idx + 3] as u32 * inv + 127) / 255).min(255) as u8;
            }
        }
    }
    let mut mask = Pixmap::new(pw, ph)
        .unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
    mask.fill(tiny_skia::Color::TRANSPARENT);
    {
        let mut p = Painter::new_on_existing(mask, s, fonts, icons);
        p.draw_text_baseline(
            &pct.to_string(),
            BATTERY_TEXT_CENTER_X,
            BATTERY_TEXT_BASELINE_Y,
            BATTERY_TEXT_SIZE,
            Color::rgba(255, 255, 255, 255),
        );
        mask = p.into_pixmap();
    }
    let mdata = mask.data();
    let fdata = fill_layer.data();
    let data = pix.data_mut();
    let width = pw as i32;
    for y in 0..ph as i32 {
        for x in 0..width {
            let idx = ((y as usize * pw as usize) + x as usize) * 4;
            let cov = mdata[idx + 3] as u32;
            if cov == 0 {
                continue;
            }
            let fill_cov = fdata[idx + 3] as u32;
            let over_fill = (cov * fill_cov + 127) / 255;
            if over_fill > 0 {
                let keep = 255 - over_fill;
                for c in 0..4 {
                    data[idx + c] = ((data[idx + c] as u32 * keep + 127) / 255) as u8;
                }
            }
            let over_bg = cov.saturating_sub(over_fill);
            if over_bg > 0 {
                let sa = (ca * over_bg + 127) / 255;
                let inv = 255 - sa;
                data[idx] =
                    ((color.r as u32 * sa + data[idx] as u32 * inv + 127) / 255) as u8;
                data[idx + 1] =
                    ((color.g as u32 * sa + data[idx + 1] as u32 * inv + 127) / 255) as u8;
                data[idx + 2] =
                    ((color.b as u32 * sa + data[idx + 2] as u32 * inv + 127) / 255) as u8;
                data[idx + 3] =
                    (sa + (data[idx + 3] as u32 * inv + 127) / 255).min(255) as u8;
            }
        }
    }
    pix
}

pub fn draw_bar(data: &BarData<'_>, fonts: &Fonts, icons: &mut IconCache, width: f32, height: f32, scale: f32, hover: Option<&HitKind>, reuse: Option<Pixmap>) -> (Pixmap, Layout) {
    let pw = (width * scale).round().max(1.0) as u32;
    let ph = (height * scale).round().max(1.0) as u32;
    let mut pixmap = match reuse {
        Some(pixmap) if pixmap.width() == pw && pixmap.height() == ph => pixmap,
        _ => Pixmap::new(pw, ph).unwrap_or_else(|| Pixmap::new(1, 1).unwrap()),
    };
    pixmap.fill(tiny_skia::Color::TRANSPARENT);
    let mut layout = Layout::default();
    let state = data.state;
    let theme = &state.theme;
    let menu_open = state.ui.menu_on_screen(data.screen);
    let mut painter = Painter::new(pixmap, scale, fonts, icons);
    painter.fill_rect(0.0, 0.0, width, height, theme.bar_bg());

    let mid_y = height / 2.0;

    let mut workspaces: Vec<&crate::bar::model::Workspace> = state
        .workspaces
        .iter()
        .filter(|ws| {
            let occupied = ws.active_window_id.is_some();
            ws.is_focused || occupied || ws.is_urgent
        })
        .collect();
    workspaces.sort_by_key(|ws| ws.idx);

    let bar_s = scale.max(0.01);
    let tile_size = even(20.0, bar_s);
    let tile_gap = snap(4.0, bar_s);
    let tile_y = snap(mid_y, bar_s) - tile_size / 2.0;
    let tile_cy = snap(mid_y, bar_s);
    let mut left_x = 0.0f32;
    if !workspaces.is_empty() {
        let mut wx = 0.0f32;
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
                tile_size,
                tile_size,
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
                wx + tile_size / 2.0,
                tile_cy,
                11.0,
                text_color,
            );
            layout.hits.push(HitBox {
                kind: HitKind::Workspace(ws.idx),
                x: wx - 4.0,
                y: tile_y - 4.0,
                w: tile_size + 8.0,
                h: tile_size + 8.0,
            });
            wx += tile_size + tile_gap;
        }
        left_x = wx - tile_gap;
    }

    if let Some(win) = state.focused_window() {
        left_x += 8.0;
        let app_id = win.app_id.as_str();
        let has_icon = !app_id.is_empty();
        if has_icon {
            let icon_size = even(16.0, bar_s);
            let px = (icon_size * bar_s).round().max(1.0) as u32;
            if let Some(icon) = painter.icons.app_icon_pixmap(app_id, px) {
                let cx = snap(left_x + 8.0, bar_s);
                painter.draw_pixmap_centered(&icon, cx, tile_cy, icon_size, icon_size);
            }
            left_x += 16.0 + 8.0;
        }
        let mut title = win.title.clone();
        if title.chars().count() > 40 {
            title = title.chars().take(39).collect::<String>() + "…";
        }
        let max_width = if has_icon { 196.0 } else { 220.0 };
        painter.draw_text_elided(&title, left_x, tile_cy, 12.0, theme.fg, max_width);
    }

    let clock_text = data.clock_text;
    let clock_w = painter.text_width(clock_text, 12.0);
    let has_dot = state.notif_count > 0;
    let dot_size = even(6.0, bar_s);
    let row_w = clock_w + if has_dot { 8.0 + dot_size } else { 0.0 };
    let pill_w = even(row_w + 14.0, bar_s);
    let pill_h = even(22.0, bar_s);
    let pill_x = (width - pill_w) / 2.0;
    let pill_y = tile_cy - pill_h / 2.0;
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
    let drawn_w = painter.draw_text_left(clock_text, content_x, tile_cy, 12.0, clock_color);
    if has_dot {
        let dot_x = snap(content_x + drawn_w + 8.0, bar_s);
        let dot_y = tile_cy - dot_size / 2.0;
        painter.fill_rrect(dot_x, dot_y, dot_size, dot_size, theme.shape_full(), clock_color);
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
    let bat_present = data.battery.present;
    let bat_w = if bat_present { BATTERY_WIDTH } else { 0.0 };
    let bat_spacing = if bat_present { 8.0 } else { 0.0 };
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
    right_items.push((tray_w, 1));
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
            layout.vis_rect = Some((rx, 0.0, *item_w, height));
            layout.hits.push(HitBox {
                kind: HitKind::Visualizer,
                x: rx,
                y: 0.0,
                w: *item_w,
                h: height,
            });
        } else if *kind == 1 {
            let mut tx = rx;
            let tray_icon = even(16.0, bar_s);
            for entry in data.tray.iter() {
                if let Some(pix) = &entry.pixmap {
                    painter.draw_pixmap_centered(
                        pix,
                        snap(tx + 9.0, bar_s),
                        tile_cy,
                        tray_icon,
                        tray_icon,
                    );
                }
                layout.hits.push(HitBox {
                    kind: HitKind::Tray(entry.key.clone()),
                    x: tx,
                    y: 6.0,
                    w: 18.0,
                    h: 18.0,
                });
                tx += 18.0 + 8.0;
            }
        } else if *kind == 2 {
            painter.draw_text_centered(&language, rx + *item_w / 2.0, tile_cy, 12.0, theme.fg);
            layout.hits.push(HitBox {
                kind: HitKind::Language,
                x: rx,
                y: 6.0,
                w: *item_w,
                h: 18.0,
            });
        } else {
            let qs_hover = hover == Some(&HitKind::Quick) && !menu_open;
            let y = pill_y;
            let h = pill_h;
            if qs_hover {
                painter.fill_rrect(rx, y, *item_w, h, theme.shape_full(), theme.fg);
            }
            let row_x = rx + (*item_w - qs_row_w) / 2.0;
            let audio_color = if qs_hover { theme.bg } else { theme.fg };
            painter.draw_material_icon(
                data.audio.icon(),
                row_x + 9.0,
                tile_cy,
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
                tile_cy,
                18.0,
                net_color,
            );
            if bat_present {
                let battery_color = if qs_hover {
                    audio_color
                } else {
                    battery_tone(theme, data.battery, audio_color)
                };
                painter.draw_battery_indicator(
                    row_x + 18.0 + 8.0 + 18.0 + 8.0,
                    tile_cy,
                    data.battery.percent,
                    battery_color,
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
    (painter.into_pixmap(), layout)
}

pub fn draw_visualizer_region(
    data: &BarData<'_>,
    fonts: &Fonts,
    icons: &mut IconCache,
    x: f32,
    width: f32,
    height: f32,
    scale: f32,
    px_x0: u32,
    px_w: u32,
    reuse: Option<Pixmap>,
) -> Pixmap {
    let ph = (height * scale).round().max(1.0) as u32;
    let mut pixmap = match reuse {
        Some(pixmap) if pixmap.width() == px_w && pixmap.height() == ph => pixmap,
        _ => Pixmap::new(px_w, ph).unwrap_or_else(|| Pixmap::new(1, 1).unwrap()),
    };
    pixmap.fill(tiny_skia::Color::TRANSPARENT);
    let mut painter = Painter::new(pixmap, scale, fonts, icons);
    let local_w = px_w as f32 / scale;
    painter.fill_rect(0.0, 0.0, local_w, height, data.state.theme.bar_bg());
    let local_x = (x * scale - px_x0 as f32) / scale;
    draw_visualizer(
        &mut painter,
        data.vis,
        data.vis_levels,
        data.vis_wave,
        local_x,
        0.0,
        width,
        height,
        data.state.theme.fg,
    );
    painter.into_pixmap()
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
            let start = n as isize - count as isize;
            let mut pts = Vec::with_capacity(count);
            for j in 0..count {
                let px = x + (j as f32 / (count - 1) as f32) * width;
                let idx = start + j as isize;
                let raw = if idx >= 0 && (idx as usize) < n {
                    wave_history[idx as usize]
                } else {
                    0.0
                };
                let value = if raw.is_finite() {
                    raw.clamp(0.0, 100.0) as f32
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
                let raw_x = levels[2 * i];
                let raw_y = levels[2 * i + 1];
                let vx = if raw_x.is_finite() {
                    raw_x.clamp(0.0, 100.0) as f32
                } else {
                    0.0
                };
                let vy = if raw_y.is_finite() {
                    raw_y.clamp(0.0, 100.0) as f32
                } else {
                    0.0
                };
                pts.push((
                    x + vx / 100.0 * width,
                    y + height - vy / 100.0 * height,
                ));
            }
            painter.stroke_polyline(&pts, settings.thickness.max(1) as f32, color);
        }
    }
}

#[derive(Clone, Debug)]
pub struct TrayMenuRowHit {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub id: i32,
    pub enabled: bool,
    pub separator: bool,
    pub has_children: bool,
    pub is_child: bool,
}

#[derive(Clone, Debug, Default)]
pub struct TrayMenuLayout {
    pub card_x: f32,
    pub card_y: f32,
    pub card_w: f32,
    pub card_h: f32,
    pub viewport_x: f32,
    pub viewport_y: f32,
    pub viewport_w: f32,
    pub viewport_h: f32,
    pub scroll: f32,
    pub max_scroll: f32,
    pub rows: Vec<TrayMenuRowHit>,
}

impl TrayMenuLayout {
    pub fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        if x < self.viewport_x
            || x >= self.viewport_x + self.viewport_w
            || y < self.viewport_y
            || y >= self.viewport_y + self.viewport_h
        {
            return None;
        }
        self.rows
            .iter()
            .position(|r| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
    }
}

pub struct TrayMenuData<'a> {
    pub state: &'a DaemonState,
    pub entries: &'a [MenuEntry],
    pub expanded: &'a HashSet<i32>,
    pub scroll: f32,
    pub hover: Option<usize>,
}

struct MenuRowSpec {
    id: i32,
    text: String,
    enabled: bool,
    separator: bool,
    checkable: bool,
    checked: bool,
    icon_name: String,
    has_children: bool,
    is_child: bool,
    show_arrow: bool,
    indent: f32,
}

impl MenuRowSpec {
    fn height(&self, scale: f32) -> f32 {
        if self.separator {
            snap(9.0, scale)
        } else {
            even(28.0, scale)
        }
    }
}

fn clean_label(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    for (i, &ch) in chars.iter().enumerate() {
        if ch == '_' {
            let next = chars.get(i + 1).copied();
            if next.map_or(true, |n| n != '_') {
                continue;
            }
        }
        out.push(ch);
    }
    out
}

fn flatten_menu_rows(entries: &[MenuEntry], expanded: &HashSet<i32>) -> Vec<MenuRowSpec> {
    let mut rows = Vec::new();
    for entry in entries {
        if !entry.visible {
            continue;
        }
        rows.push(MenuRowSpec {
            id: entry.id,
            text: clean_label(&entry.text),
            enabled: entry.enabled,
            separator: entry.separator,
            checkable: entry.checkable,
            checked: entry.checked,
            icon_name: entry.icon_name.clone(),
            has_children: entry.has_children,
            is_child: false,
            show_arrow: entry.has_children,
            indent: 0.0,
        });
        if entry.has_children && expanded.contains(&entry.id) {
            for child in &entry.children {
                if !child.visible {
                    continue;
                }
                rows.push(MenuRowSpec {
                    id: child.id,
                    text: clean_label(&child.text),
                    enabled: child.enabled,
                    separator: child.separator,
                    checkable: child.checkable,
                    checked: child.checked,
                    icon_name: child.icon_name.clone(),
                    has_children: child.has_children,
                    is_child: true,
                    show_arrow: false,
                    indent: 12.0,
                });
            }
        }
    }
    rows
}

pub(crate) fn text_line_height(fonts: &Fonts, size: f32, scale: f32) -> f32 {
    fonts
        .text
        .as_ref()
        .and_then(|font| font.horizontal_line_metrics(size * scale))
        .map(|m| m.new_line_size / scale)
        .unwrap_or(size * 1.2)
}

fn snap(v: f32, scale: f32) -> f32 {
    (v * scale).round() / scale
}

fn even(v: f32, scale: f32) -> f32 {
    let s = scale.max(0.01);
    (v * s / 2.0).round() * 2.0 / s
}

pub fn tray_menu_card_size(
    fonts: &Fonts,
    entries: &[MenuEntry],
    expanded: &HashSet<i32>,
    scale: f32,
) -> (f32, f32) {
    let specs = flatten_menu_rows(entries, expanded);
    let s = scale.max(0.01);
    let empty_height = snap(text_line_height(fonts, 12.0, s), s);
    let content_height = if specs.is_empty() {
        empty_height
    } else {
        specs.iter().map(|spec| spec.height(s)).sum::<f32>()
    };
    (
        snap(240.0, s),
        snap((content_height + 16.0).min(380.0), s),
    )
}

pub fn draw_tray_menu(
    data: &TrayMenuData<'_>,
    fonts: &Fonts,
    icons: &mut IconCache,
    width: f32,
    height: f32,
    scale: f32,
) -> (Pixmap, TrayMenuLayout) {
    let pw = (width * scale).round().max(1.0) as u32;
    let ph = (height * scale).round().max(1.0) as u32;
    let mut pixmap = Pixmap::new(pw, ph).unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
    pixmap.fill(tiny_skia::Color::TRANSPARENT);
    let theme = &data.state.theme;
    let specs = flatten_menu_rows(data.entries, data.expanded);
    let s = scale.max(0.01);
    let empty_height = snap(text_line_height(fonts, 12.0, s), s);
    let content_height = if specs.is_empty() {
        empty_height
    } else {
        specs.iter().map(|spec| spec.height(s)).sum::<f32>()
    };
    let card_w = width.max(1.0);
    let card_h = height.max(1.0);
    let card_px_w = (card_w * s).round().max(1.0);
    let card_px_h = (card_h * s).round().max(1.0);
    let margin_px = (8.0 * s).round().max(1.0);
    let viewport_px_w = (card_px_w - margin_px * 2.0).max(1.0);
    let viewport_px_h = (card_px_h - margin_px * 2.0).max(1.0);
    let viewport_x = margin_px / s;
    let viewport_y = margin_px / s;
    let viewport_w = viewport_px_w / s;
    let viewport_h = viewport_px_h / s;
    let max_scroll = (content_height - viewport_h).max(0.0);
    let scroll = data.scroll.clamp(0.0, max_scroll);
    let mut layout = TrayMenuLayout {
        card_x: 0.0,
        card_y: 0.0,
        card_w,
        card_h,
        viewport_x,
        viewport_y,
        viewport_w,
        viewport_h,
        scroll,
        max_scroll,
        rows: Vec::new(),
    };
    let mut y = 0.0;
    for spec in &specs {
        let h = spec.height(s);
        layout.rows.push(TrayMenuRowHit {
            x: viewport_x + spec.indent,
            y: viewport_y - scroll + y,
            w: (viewport_w - spec.indent).max(0.0),
            h,
            id: spec.id,
            enabled: spec.enabled,
            separator: spec.separator,
            has_children: spec.has_children,
            is_child: spec.is_child,
        });
        y += h;
    }
    let cw = viewport_px_w as u32;
    let ch = viewport_px_h as u32;
    let mut content = Pixmap::new(cw, ch).unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
    content.fill(tiny_skia::Color::TRANSPARENT);
    {
        let mut p = Painter::new(content, s, fonts, icons);
        if specs.is_empty() {
            p.draw_text_centered(
                "No actions",
                viewport_w / 2.0,
                empty_height / 2.0,
                12.0,
                theme.on_surface_variant,
            );
        } else {
            let mut y = 0.0;
            for (idx, spec) in specs.iter().enumerate() {
                let h = spec.height(s);
                let row_x = spec.indent;
                let row_y = y - scroll;
                let row_w = (viewport_w - spec.indent).max(0.0);
                if row_y + h > 0.0 && row_y < viewport_h {
                    let hovered = data.hover == Some(idx);
                    draw_tray_menu_row(
                        &mut p,
                        spec,
                        row_x,
                        row_y,
                        row_w,
                        h,
                        hovered,
                        theme,
                        s,
                    );
                }
                y += h;
            }
        }
        content = p.into_pixmap();
    }
    let content = Rc::new(content);
    let mut painter = Painter::new(pixmap, s, fonts, icons);
    let card_color = theme
        .surface_container_low
        .with_alpha(theme.surface_alpha());
    let radius = theme.corner.round() as f32;
    painter.fill_rrect(0.0, 0.0, card_w, card_h, radius, card_color);
    let hairline = 1.0 / s;
    painter.stroke_rrect(
        0.0,
        0.0,
        card_w,
        card_h,
        radius,
        hairline,
        theme.primary,
    );
    let card_inner_w = (card_px_w - 2.0).max(1.0);
    let card_inner_h = (card_px_h - 2.0).max(1.0);
    painter.set_clip_rounded(
        1.0,
        1.0,
        card_inner_w,
        card_inner_h,
        1.0,
        1.0,
        card_inner_w,
        card_inner_h,
        (radius * s - 1.0).max(0.0),
    );
    painter.draw_pixmap_at(&content, viewport_x, viewport_y);
    (painter.into_pixmap(), layout)
}

fn draw_tray_menu_row(
    p: &mut Painter<'_>,
    spec: &MenuRowSpec,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    hovered: bool,
    theme: &Theme,
    scale: f32,
) {
    let s = scale.max(0.01);
    if spec.separator {
        let hairline = 1.0 / s;
        let line_w = (w - 16.0).max(0.0);
        let line_x = x + (w - line_w) / 2.0;
        let line_y = snap(y + (h - hairline) / 2.0, s);
        let alpha = (theme.on_surface_variant.a as f32 * 0.4).round() as u8;
        let color = Color {
            a: alpha,
            ..theme.on_surface_variant
        };
        p.fill_rect(line_x, line_y, line_w, hairline, color);
        return;
    }
    if hovered && spec.enabled {
        let color = Color {
            r: theme.on_surface.r,
            g: theme.on_surface.g,
            b: theme.on_surface.b,
            a: (0.08_f32 * 255.0).round() as u8,
        };
        p.fill_rrect(x, y, w, h, theme.shape_small(), color);
    }
    let mid_y = snap(y + h / 2.0, s);
    let icon_cx = snap(x + 10.0 + 8.0, s);
    if spec.checkable {
        if spec.checked {
            let check_size = even(14.0, s);
            p.draw_material_icon("check", icon_cx, mid_y, check_size, theme.on_surface);
        } else {
            let hw = 1.0 / s;
            let box_size = even(8.0, s);
            p.stroke_rect(
                icon_cx - box_size / 2.0,
                mid_y - box_size / 2.0,
                box_size,
                box_size,
                hw,
                theme.outline_role,
            );
        }
    } else if !spec.icon_name.is_empty() {
        let icon_size = even(16.0, s);
        let px = (icon_size * s).round().max(1.0) as u32;
        let pix = if spec.icon_name.starts_with('/') {
            p.icons.file_pixmap(Path::new(&spec.icon_name), px)
        } else {
            p.icons.themed_pixmap(&spec.icon_name, px)
        };
        if let Some(pix) = pix {
            p.draw_pixmap_centered(&pix, icon_cx, mid_y, icon_size, icon_size);
        }
    }
    let text_x = x + 10.0 + 16.0 + 8.0;
    let arrow_extra = if spec.show_arrow { 8.0 + 14.0 } else { 0.0 };
    let max_w = (w - 20.0 - 16.0 - 8.0 - arrow_extra).max(0.0);
    let color = if spec.enabled {
        theme.on_surface
    } else {
        theme.on_surface_variant
    };
    p.draw_text_elided(&spec.text, text_x, mid_y, 12.0, color, max_w);
    if spec.show_arrow {
        let arrow_size = even(14.0, s);
        let arrow_cx = snap(x + w - 10.0, s) - arrow_size / 2.0;
        p.draw_material_icon("chevron-right", arrow_cx, mid_y, arrow_size, theme.on_surface);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn painter_setup() -> (Fonts, IconCache) {
        (Fonts::load(), IconCache::new("sharkshell-material".to_string()))
    }

    #[test]
    fn stroke_arc_draws_ring_without_filling_center() {
        let mut pix = Pixmap::new(64, 64).unwrap();
        pix.fill(tiny_skia::Color::TRANSPARENT);
        let (fonts, mut icons) = painter_setup();
        let mut p = Painter::new_on_existing(pix, 1.0, &fonts, &mut icons);
        p.stroke_arc(
            32.0,
            32.0,
            20.0,
            -std::f32::consts::FRAC_PI_2,
            std::f32::consts::TAU,
            3.0,
            Color::rgba(255, 0, 0, 255),
        );
        let pix = p.into_pixmap();
        assert!(pix.pixel(32, 12).unwrap().alpha() > 0);
        assert_eq!(pix.pixel(32, 32).unwrap().alpha(), 0);
    }

    #[test]
    fn draw_pixmap_rect_clips_corners_with_radius() {
        let mut src = Pixmap::new(4, 4).unwrap();
        src.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 255));
        let mut dst = Pixmap::new(20, 20).unwrap();
        dst.fill(tiny_skia::Color::TRANSPARENT);
        let (fonts, mut icons) = painter_setup();
        let mut p = Painter::new_on_existing(dst, 1.0, &fonts, &mut icons);
        p.draw_pixmap_rect(&src, 0.0, 0.0, 20.0, 20.0, 10.0, true);
        let pix = p.into_pixmap();
        assert!(pix.pixel(10, 10).unwrap().alpha() > 0);
        assert_eq!(pix.pixel(0, 0).unwrap().alpha(), 0);
    }

    #[test]
    fn volume_icons_keep_the_speaker_anchored() {
        let (fonts, mut icons) = painter_setup();
        let mut lefts = Vec::new();
        for name in [
            "audio-volume-low",
            "audio-volume-medium",
            "audio-volume-high",
            "audio-volume-muted",
        ] {
            let mut pix = Pixmap::new(40, 40).unwrap();
            pix.fill(tiny_skia::Color::TRANSPARENT);
            let mut p = Painter::new_on_existing(pix, 1.0, &fonts, &mut icons);
            p.draw_material_icon(name, 20.0, 20.0, 20.0, Color::rgba(255, 255, 255, 255));
            let pix = p.into_pixmap();
            let mut min_x = 40u32;
            for y in 0..40u32 {
                for x in 0..40u32 {
                    if pix.pixel(x, y).unwrap().alpha() > 0 {
                        min_x = min_x.min(x);
                    }
                }
            }
            assert!(min_x < 40);
            lefts.push(min_x);
        }
        assert!(lefts.iter().all(|left| *left == lefts[0]), "{lefts:?}");
    }

    #[test]
    fn fill_rrect_snaps_the_right_edge() {
        let mut pix = Pixmap::new(356, 20).unwrap();
        pix.fill(tiny_skia::Color::TRANSPARENT);
        let (fonts, mut icons) = painter_setup();
        let mut p = Painter::new_on_existing(pix, 1.0, &fonts, &mut icons);
        p.fill_rrect(
            266.5,
            0.0,
            73.5,
            20.0,
            0.0,
            Color::rgba(255, 255, 255, 255),
        );
        let pix = p.into_pixmap();
        assert_eq!(pix.pixel(266, 10).unwrap().alpha(), 0);
        assert!(pix.pixel(267, 10).unwrap().alpha() > 0);
        assert!(pix.pixel(339, 10).unwrap().alpha() > 0);
        assert_eq!(pix.pixel(340, 10).unwrap().alpha(), 0);
    }

    #[test]
    fn battery_cuts_percentage_out_of_full_fill() {
        let (fonts, mut icons) = painter_setup();
        let pix = battery_pixmap(
            &fonts,
            &mut icons,
            100,
            Color::rgba(255, 255, 255, 255),
            1.0,
        );
        let mut holes = 0;
        let mut filled = 0;
        for y in 4..10 {
            for x in 3..20 {
                let alpha = pix.pixel(x, y).unwrap().alpha();
                if alpha < 128 {
                    holes += 1;
                } else if alpha > 200 {
                    filled += 1;
                }
            }
        }
        assert!(holes > 0);
        assert!(filled > 0);
    }

    #[test]
    fn battery_draws_unfilled_percentage_in_foreground() {
        let (fonts, mut icons) = painter_setup();
        let pix = battery_pixmap(
            &fonts,
            &mut icons,
            50,
            Color::rgba(255, 255, 255, 255),
            1.0,
        );
        let mut right_text = 0;
        for y in 4..10 {
            for x in 12..20 {
                let pixel = pix.pixel(x, y).unwrap();
                if pixel.alpha() > 0 && pixel.red() > 0 {
                    right_text += 1;
                }
            }
        }
        assert!(right_text > 0);
    }

    #[test]
    fn battery_body_has_rounded_corners() {
        let (fonts, mut icons) = painter_setup();
        let pix = battery_pixmap(
            &fonts,
            &mut icons,
            72,
            Color::rgba(255, 255, 255, 255),
            1.0,
        );
        assert_eq!(pix.pixel(0, 0).unwrap().alpha(), 0);
        assert!(pix.pixel(0, 8).unwrap().alpha() > 0);
        assert!(pix.pixel(24, 8).unwrap().alpha() > 200);
    }

    #[test]
    fn battery_tone_marks_low_and_charging() {
        let theme = Theme::default();
        let base = theme.fg;
        let low = BatteryState {
            present: true,
            percent: 15,
            status: "Discharging".to_string(),
        };
        assert_eq!(battery_tone(&theme, &low, base), theme.error);
        let charging = BatteryState {
            present: true,
            percent: 15,
            status: "Charging".to_string(),
        };
        assert_eq!(battery_tone(&theme, &charging, base), theme.primary);
        let full = BatteryState {
            present: true,
            percent: 100,
            status: "Full".to_string(),
        };
        assert_eq!(battery_tone(&theme, &full, base), base);
    }

    #[test]
    fn wrap_text_lines_keeps_paragraphs_and_limits() {
        let (fonts, mut icons) = painter_setup();
        let p = Painter::new_on_existing(Pixmap::new(8, 8).unwrap(), 1.0, &fonts, &mut icons);
        let lines = p.wrap_text_lines("first\nsecond", 12.0, 1000.0);
        assert_eq!(lines, vec!["first".to_string(), "second".to_string()]);
    }
}
