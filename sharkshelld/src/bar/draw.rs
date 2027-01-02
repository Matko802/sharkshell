use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;

use tiny_skia::{
    FillRule, FilterQuality, GradientStop, LineCap, LineJoin, Mask, Paint, PathBuilder,
    Pixmap, PixmapMut, PixmapPaint, Point, RadialGradient, Rect, SpreadMode, Stroke, Transform,
};

use crate::bar::icons::{
    material_codepoint, material_icon_outlined, material_symbol_path, Fonts, IconCache,
};
use crate::bar::model::{
    wave_window, AudioState, BatteryState, Color, DaemonState, Theme, VisMode, VisSettings,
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
    pub clock_rect: Option<(f32, f32, f32, f32)>,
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
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn transform_pixmap(
    pix: &Pixmap,
    w: f32,
    h: f32,
    radius: f32,
    rotation_deg: f32,
    cover: bool,
    scale: f32,
) -> Option<Pixmap> {
    if pix.width() == 0 || pix.height() == 0 || w <= 0.0 || h <= 0.0 {
        return None;
    }
    let dw = (w * scale).round().max(1.0);
    let dh = (h * scale).round().max(1.0);
    let mut tmp = Pixmap::new(dw as u32, dh as u32)?;
    let sw = pix.width() as f32;
    let sh = pix.height() as f32;
    let sx = dw / sw;
    let sy = dh / sh;
    let k = if cover { sx.max(sy) } else { sx.min(sy) };
    let ox = (dw - sw * k) / 2.0;
    let oy = (dh - sh * k) / 2.0;
    let mask = if radius > 0.0 {
        let r = (radius * scale).round().max(0.0).min(dw / 2.0).min(dh / 2.0);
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
    tmp.as_mut()
        .draw_pixmap(0, 0, pix.as_ref(), &paint, transform, mask.as_ref());
    Some(tmp)
}

#[allow(clippy::too_many_arguments)]
fn fill_clip_mask(
    data: &mut [u8],
    width: u32,
    height: u32,
    cx0: i32,
    cy0: i32,
    cx1: i32,
    cy1: i32,
    rx: i32,
    ry: i32,
    rw: i32,
    rh: i32,
    radius: f32,
) {
    let w = width as i32;
    let h = height as i32;
    let cx0 = cx0.max(0);
    let cy0 = cy0.max(0);
    let cx1 = cx1.min(w);
    let cy1 = cy1.min(h);
    if cx0 >= cx1 || cy0 >= cy1 {
        return;
    }
    let row_bytes = width as usize;
    let has_round = radius > 0.0 && rw > 0 && rh > 0;
    if !has_round {
        let x0 = cx0 as usize;
        let x1 = cx1 as usize;
        for y in cy0..cy1 {
            let start = y as usize * row_bytes;
            if let Some(row) = data.get_mut(start..start + row_bytes) {
                row[x0..x1].fill(255);
            }
        }
        return;
    }
    let r = radius.min(rw as f32 / 2.0).min(rh as f32 / 2.0);
    let y0 = cy0.max(ry);
    let y1 = cy1.min(ry + rh);
    let x0 = cx0.max(rx);
    let x1 = cx1.min(rx + rw);
    if y0 >= y1 || x0 >= x1 {
        return;
    }
    let top_corner_end = ry as f32 + r;
    let bottom_corner_start = (ry + rh) as f32 - r;
    if r <= 0.0 || (y0 as f32 >= top_corner_end && y1 as f32 <= bottom_corner_start) {
        let x0 = x0 as usize;
        let x1 = x1 as usize;
        for y in y0..y1 {
            let start = y as usize * row_bytes;
            if let Some(row) = data.get_mut(start..start + row_bytes) {
                row[x0..x1].fill(255);
            }
        }
        return;
    }
    for y in y0..y1 {
        let yf = y as f32;
        let full_row = yf >= top_corner_end && yf + 1.0 <= bottom_corner_start;
        let (left, right) = if full_row {
            (rx as f32, (rx + rw) as f32)
        } else {
            let mut lsum = 0.0;
            let mut rsum = 0.0;
            for i in 0..4 {
                let sy = yf + (i as f32 + 0.5) * 0.25;
                let inset = if sy < top_corner_end {
                    let dy = top_corner_end - sy;
                    r - (r * r - dy * dy).max(0.0).sqrt()
                } else if sy > bottom_corner_start {
                    let dy = sy - bottom_corner_start;
                    r - (r * r - dy * dy).max(0.0).sqrt()
                } else {
                    0.0
                };
                lsum += rx as f32 + inset;
                rsum += (rx + rw) as f32 - inset;
            }
            (lsum * 0.25, rsum * 0.25)
        };
        let x_start = (left.floor() as i32).max(x0);
        let x_end = (right.ceil() as i32).min(x1);
        if x_start >= x_end {
            continue;
        }
        let start = y as usize * row_bytes;
        let Some(row) = data.get_mut(start..start + row_bytes) else {
            continue;
        };
        let full0 = (left.ceil() as i32).max(x_start);
        let full1 = (right.floor() as i32).min(x_end);
        if full0 < full1 {
            row[full0 as usize..full1 as usize].fill(255);
        }
        let p0_end = full0.min(x_end);
        for x in x_start..p0_end {
            let cov = (right.min(x as f32 + 1.0) - left.max(x as f32)).clamp(0.0, 1.0);
            row[x as usize] = (cov * 255.0 + 0.5) as u8;
        }
        let p1_start = full1.max(x_start);
        for x in p1_start..x_end {
            let cov = (right.min(x as f32 + 1.0) - left.max(x as f32)).clamp(0.0, 1.0);
            row[x as usize] = (cov * 255.0 + 0.5) as u8;
        }
    }
}

pub struct Painter<'a> {
    pixmap: Option<Pixmap>,
    width: u32,
    height: u32,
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
        let width = pixmap.width();
        let height = pixmap.height();
        let scene = gpu::new_scene_for(width, height);
        Painter {
            pixmap: Some(pixmap),
            width,
            height,
            scale,
            fonts,
            icons,
            scene,
            offset_x: 0.0,
            offset_y: 0.0,
            clip_active: false,
            clip_rect: None,
            clip_mask: None,
        }
    }

    pub(crate) fn from_scene(
        scene: gpu::Scene,
        width: u32,
        height: u32,
        scale: f32,
        fonts: &'a Fonts,
        icons: &'a mut IconCache,
    ) -> Self {
        Painter {
            pixmap: None,
            width,
            height,
            scale,
            fonts,
            icons,
            scene: Some(scene),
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
        let width = pixmap.width();
        let height = pixmap.height();
        Painter {
            pixmap: Some(pixmap),
            width,
            height,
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

    pub(crate) fn scale(&self) -> f32 {
        self.scale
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
        let pw = self.width as f32;
        let ph = self.height as f32;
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
        let w = self.width;
        let h = self.height;
        let Some(pixmap) = self.pixmap.as_mut() else { return };
        if let Some(mut canvas) = PixmapMut::from_bytes(pixmap.data_mut(), w, h) {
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
        let Some(pixmap) = self.pixmap.as_mut() else { return };
        scene.render_cpu(pixmap);
    }

    pub(crate) fn draw_background_image(&mut self, pixmap: &Rc<Pixmap>) {
        if pixmap.width() == 0 || pixmap.height() == 0 {
            return;
        }
        let pw = self.width as f32;
        let ph = self.height as f32;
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
        let w = self.width;
        let h = self.height;
        let Some(frame) = self.pixmap.as_mut() else { return };
        let Some(mut canvas) = PixmapMut::from_bytes(frame.data_mut(), w, h) else {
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
        let x = (x + self.offset_x).round();
        let y = (y + self.offset_y).round();
        let w = w.round().max(1.0);
        let h = h.round().max(1.0);
        let (round_x, round_y, round_w, round_h, radius) = match round {
            Some((rx, ry, rw, rh, r)) if r > 0.0 && rw > 0.0 && rh > 0.0 => (
                (rx + self.offset_x).round(),
                (ry + self.offset_y).round(),
                rw.round().max(1.0),
                rh.round().max(1.0),
                r.max(0.0),
            ),
            _ => (0.0, 0.0, 0.0, 0.0, 0.0),
        };
        if self.scene.is_some() {
            if self.clip_active || self.clip_rect.is_some() {
                self.clear_clip();
            }
            self.clip_rect = Some([x, y, x + w, y + h]);
            let Some(scene) = self.scene.as_mut() else {
                return;
            };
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
        self.clip_active = false;
        self.clip_rect = Some([x, y, x + w, y + h]);
        let mut mask = match self.clip_mask.take() {
            Some(mask) if mask.width() == self.width && mask.height() == self.height => mask,
            _ => match Mask::new(self.width, self.height) {
                Some(mask) => mask,
                None => return,
            },
        };
        mask.data_mut().fill(0);
        fill_clip_mask(
            mask.data_mut(),
            self.width,
            self.height,
            x.round() as i32,
            y.round() as i32,
            (x + w).round() as i32,
            (y + h).round() as i32,
            round_x.round() as i32,
            round_y.round() as i32,
            round_w.round() as i32,
            round_h.round() as i32,
            radius,
        );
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
        let Some(mut pixmap) = self.pixmap.take() else {
            return Pixmap::new(1, 1).unwrap_or_else(|| panic!("pixmap"));
        };
        if let Some(mut scene) = scene {
            if self.clip_active {
                scene.commands.push(GpuCommand::ClipPop);
            }
            gpu::draw_scene(&scene, &mut pixmap);
        }
        pixmap
    }

    pub(crate) fn into_scene(mut self) -> Option<gpu::Scene> {
        let mut scene = self.scene.take()?;
        if self.clip_active {
            scene.commands.push(GpuCommand::ClipPop);
        }
        Some(scene)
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
        let Some(pixmap) = self.pixmap.as_mut() else { return };
        pixmap.as_mut().fill_rect(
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
        let Some(pixmap) = self.pixmap.as_mut() else { return };
        pixmap.as_mut().fill_path(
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
        let pw = self.width as i32;
        let ph = self.height as i32;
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
        let pw_full = self.width;
        let ph_full = self.height;
        let Some(frame) = self.pixmap.as_mut() else { return };
        let Some(mut canvas) = PixmapMut::from_bytes(frame.data_mut(), pw_full, ph_full) else {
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
        let pw = self.width as i32;
        let ph = self.height as i32;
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
        let pw_full = self.width;
        let ph_full = self.height;
        let Some(frame) = self.pixmap.as_mut() else { return };
        let Some(mut canvas) = PixmapMut::from_bytes(frame.data_mut(), pw_full, ph_full) else {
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
        let pw = self.width as i32;
        let ph = self.height as i32;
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
        let Some(frame) = self.pixmap.as_mut() else { return };
        let data = frame.data_mut();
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
        let left = (cx * self.scale + self.offset_x - metrics.width as f32 / 2.0).round();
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
                if self.draw_glyph_centered(
                    ch,
                    cx,
                    cy,
                    size,
                    color,
                    material_icon_outlined(name),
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
        let (w0, h0) = (self.width, self.height);
        let Some(frame) = self.pixmap.as_mut() else { return };
        let mut canvas = PixmapMut::from_bytes(frame.data_mut(), w0, h0).unwrap();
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

    pub(crate) fn draw_texture_at_opacity(
        &mut self,
        pix: &Rc<Pixmap>,
        key: gpu::TextureKey,
        x: f32,
        y: f32,
        opacity: f32,
    ) {
        if let Some(scene) = self.scene.as_mut() {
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
            scene.commands.push(GpuCommand::Texture {
                x: px,
                y: py,
                w: src_w as f32,
                h: src_h as f32,
                pixmap: Rc::clone(pix),
                key,
                opacity,
                filter: gpu::Filter::Nearest,
            });
            return;
        }
        self.draw_pixmap_at_opacity(pix, x, y, opacity);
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
        let (w0, h0) = (self.width, self.height);
        let Some(frame) = self.pixmap.as_mut() else { return };
        let Some(mut canvas) = PixmapMut::from_bytes(frame.data_mut(), w0, h0) else {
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
        let Some(pixmap) = self.pixmap.as_mut() else { return };
        pixmap.as_mut().stroke_path(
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
        let Some(tmp) = transform_pixmap(
            pix,
            w,
            h,
            radius,
            rotation_deg,
            cover,
            self.scale,
        ) else {
            return;
        };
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
        let ox = self.offset_x;
        let oy = self.offset_y;
        let snap = |px: f32, py: f32| {
            (
                (px * s + ox - half).round() + half,
                (py * s + oy - half).round() + half,
            )
        };
        if let Some(scene) = self.scene.as_mut() {
            let mut prev = snap(points[0].0, points[0].1);
            for &(px, py) in &points[1..] {
                let next = snap(px, py);
                scene.commands.push(GpuCommand::Segment {
                    ax: prev.0,
                    ay: prev.1,
                    bx: next.0,
                    by: next.1,
                    width,
                    color: [color.r, color.g, color.b, color.a],
                    round_cap,
                });
                prev = next;
            }
            return;
        }
        let mut pb = PathBuilder::new();
        let first = snap(points[0].0, points[0].1);
        pb.move_to(first.0, first.1);
        for &(px, py) in &points[1..] {
            let next = snap(px, py);
            pb.line_to(next.0, next.1);
        }
        let Some(path) = pb.finish() else { return };
        let paint = self.paint(color);
        let stroke = Stroke {
            width,
            line_cap: if round_cap { LineCap::Round } else { LineCap::Square },
            line_join: LineJoin::Round,
            ..Default::default()
        };
        let Some(pixmap) = self.pixmap.as_mut() else { return };
        pixmap.as_mut().stroke_path(
            &path,
            &paint,
            &stroke,
            Transform::identity(),
            self.clip_mask.as_ref(),
        );
    }

    pub(crate) fn stroke_polyline_wave(
        &mut self,
        points: &mut Vec<(f32, f32)>,
        width: f32,
        color: Color,
    ) {
        if points.len() < 2 || color.a == 0 {
            return;
        }
        if self.scene.is_some() || self.clip_mask.is_some() {
            self.stroke_polyline(points.as_slice(), width, color);
            return;
        }
        let s = self.scale;
        let width_px = (width * s).round().max(1.0);
        let half = width_px * 0.5;
        let ox = self.offset_x;
        let oy = self.offset_y;
        for p in points.iter_mut() {
            let px = (p.0 * s + ox - half).round() + half;
            let py = (p.1 * s + oy - half).round() + half;
            *p = (px, py);
        }
        let limit = half + 0.5;
        let limit2 = limit * limit;
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for &(px, py) in points.iter() {
            min_x = min_x.min(px);
            max_x = max_x.max(px);
            min_y = min_y.min(py);
            max_y = max_y.max(py);
        }
        let Some(pixmap) = self.pixmap.as_mut() else {
            return;
        };
        let pw = pixmap.width() as i32;
        let ph = pixmap.height() as i32;
        if pw <= 0 || ph <= 0 {
            return;
        }
        let c0 = (min_x - limit).floor().max(0.0) as i32;
        let c1 = (max_x + limit).ceil().min(pw as f32) as i32;
        let r0 = (min_y - limit).floor().max(0.0) as i32;
        let r1 = (max_y + limit).ceil().min(ph as f32) as i32;
        if c0 >= c1 || r0 >= r1 {
            return;
        }
        let stride = pw as usize * 4;
        let data = pixmap.data_mut();
        let seg_count = points.len() - 1;
        let mut seg_start = 0usize;
        let mut seg_end = 0usize;
        for col in c0..c1 {
            let pxc = col as f32 + 0.5;
            let xmin = pxc - limit;
            let xmax = pxc + limit;
            while seg_start < seg_count && points[seg_start + 1].0 < xmin {
                seg_start += 1;
            }
            if seg_end < seg_start {
                seg_end = seg_start;
            }
            while seg_end < seg_count && points[seg_end].0 <= xmax {
                seg_end += 1;
            }
            if seg_start >= seg_end {
                continue;
            }
            for row in r0..r1 {
                let pyc = row as f32 + 0.5;
                let mut best = limit2;
                let mut hit = false;
                for i in seg_start..seg_end {
                    let (ax, ay) = points[i];
                    let (bx, by) = points[i + 1];
                    let vx = bx - ax;
                    let vy = by - ay;
                    let wx = pxc - ax;
                    let wy = pyc - ay;
                    let len2 = vx * vx + vy * vy;
                    let t = if len2 > 0.0 {
                        ((wx * vx + wy * vy) / len2).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let dx = wx - vx * t;
                    let dy = wy - vy * t;
                    let d2 = dx * dx + dy * dy;
                    if d2 < best {
                        best = d2;
                        hit = true;
                    }
                }
                if !hit {
                    continue;
                }
                let d = best.sqrt();
                let cov = (half + 0.5 - d).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let off = row as usize * stride + col as usize * 4;
                let alpha = color.a as f32 / 255.0 * cov;
                let inv = 1.0 - alpha;
                let src_r = color.r as f32 * alpha;
                let src_g = color.g as f32 * alpha;
                let src_b = color.b as f32 * alpha;
                let src_a = color.a as f32 * cov;
                data[off] = (src_r + data[off] as f32 * inv).round().clamp(0.0, 255.0) as u8;
                data[off + 1] =
                    (src_g + data[off + 1] as f32 * inv).round().clamp(0.0, 255.0) as u8;
                data[off + 2] =
                    (src_b + data[off + 2] as f32 * inv).round().clamp(0.0, 255.0) as u8;
                data[off + 3] =
                    (src_a + data[off + 3] as f32 * inv).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

fn battery_tone(theme: &Theme, battery: &BatteryState, fallback: Color) -> Color {
    if battery.status.eq_ignore_ascii_case("Charging") {
        return theme.primary;
    }
    if battery.percent <= 20 && !battery.status.eq_ignore_ascii_case("Full") {
        return theme.error;
    }
    fallback
}

pub fn draw_bar(
    data: &BarData<'_>,
    fonts: &Fonts,
    icons: &mut IconCache,
    width: f32,
    height: f32,
    scale: f32,
    hover: Option<&HitKind>,
    vis_points: &mut Vec<(f32, f32)>,
    patch_px: Option<(u32, u32)>,
    reuse: Option<Pixmap>,
) -> (Pixmap, Layout) {
    let pw = (width * scale).round().max(1.0) as u32;
    let ph = (height * scale).round().max(1.0) as u32;
    let mut pixmap = match reuse {
        Some(pixmap) if pixmap.width() == pw && pixmap.height() == ph => pixmap,
        _ => Pixmap::new(pw, ph).unwrap_or_else(|| Pixmap::new(1, 1).unwrap()),
    };
    if let Some((px0, px1)) = patch_px {
        let x0 = (px0 as usize).min(pixmap.width() as usize);
        let x1 = (px1 as usize).min(pixmap.width() as usize);
        if x1 > x0 {
            let stride = pixmap.width() as usize * 4;
            let rows = pixmap.height() as usize;
            let pixels = pixmap.data_mut();
            for row in 0..rows {
                let off = row * stride + x0 * 4;
                pixels[off..off + (x1 - x0) * 4].fill(0);
            }
        }
    } else {
        pixmap.fill(tiny_skia::Color::TRANSPARENT);
    }
    let mut layout = Layout::default();
    let state = data.state;
    let theme = &state.theme;
    let clip_x = patch_px.map(|(a, b)| (a as f32 / scale, b as f32 / scale));
    let mut painter = Painter::new_on_existing(pixmap, scale, fonts, icons);
    if let Some((px0, px1)) = patch_px {
        let x0 = (px0 as usize).min(pw as usize) as f32;
        let x1 = (px1 as usize).min(pw as usize) as f32;
        if x1 > x0 {
            painter.fill_rect_px(x0, 0.0, x1 - x0, ph as f32, theme.bar_bg());
        }
    } else {
        painter.fill_rect(0.0, 0.0, width, height, theme.bar_bg());
    }
    let visible = |x0: f32, x1: f32| -> bool {
        match clip_x {
            Some((c0, c1)) => {
                let pad = 1.0 / scale.max(0.01);
                x1 >= c0 - pad && x0 <= c1 + pad
            }
            None => true,
        }
    };

    let mid_y = height / 2.0;

    let bar_s = scale.max(0.01);
    let tile_size = even(20.0, bar_s);
    let tile_gap = snap(4.0, bar_s);
    let tile_y = snap(mid_y, bar_s) - tile_size / 2.0;
    let tile_cy = snap(mid_y, bar_s);
    let mut left_x = 0.0f32;
    let mut any_workspace = false;
    {
        let mut wx = 0.0f32;
        for ws in state.workspaces.iter().filter(|ws| {
            let occupied = ws.active_window_id.is_some();
            ws.is_focused || occupied || ws.is_urgent
        }) {
            any_workspace = true;
            if visible(wx, wx + tile_size) {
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
            }
            wx += tile_size + tile_gap;
        }
        if any_workspace {
            left_x = wx - tile_gap;
        }
    }

    if let Some(win) = state.focused_window() {
        left_x += 8.0;
        let app_id = win.app_id.as_str();
        let has_icon = !app_id.is_empty();
        let max_width = if has_icon { 196.0 } else { 220.0 };
        let section_end = left_x + if has_icon { 24.0 } else { 0.0 } + max_width;
        if visible(left_x, section_end) {
            if has_icon {
                let icon_size = even(16.0, bar_s);
                let px = (icon_size * bar_s).round().max(1.0) as u32;
                if let Some(icon) = painter.icons.app_icon_pixmap(app_id, px) {
                    let cx = snap(left_x + 8.0, bar_s);
                    painter.draw_pixmap_centered(&icon, cx, tile_cy, icon_size, icon_size);
                }
                left_x += 16.0 + 8.0;
            }
            let long_title;
            let title = if win.title.chars().count() > 40 {
                let mut text: String = win.title.chars().take(39).collect();
                text.push('…');
                long_title = text;
                long_title.as_str()
            } else {
                win.title.as_str()
            };
            painter.draw_text_elided(title, left_x, tile_cy, 12.0, theme.fg, max_width);
        }
    }

    let clock_patch =
        bar_clock_patch_rect(fonts, state, data.clock_text, width, height, scale);
    if visible(clock_patch.0, clock_patch.0 + clock_patch.2) {
        let (clock_hit, clock_rect) = draw_bar_clock_segment(
            &mut painter,
            fonts,
            state,
            data.clock_text,
            width,
            height,
            scale,
            hover,
        );
        layout.hits.push(clock_hit);
        layout.clock_rect = Some(clock_rect);
    }

    let pill_h = even(22.0, bar_s);
    let pill_y = tile_cy - pill_h / 2.0;
    let language = state.language_label_cow();
    let lang_w = painter.text_width(&language, 12.0) + 14.0;
    let audio_w = 18.0f32;
    let net_w = 18.0f32;
    let bat_name = data.battery.icon();
    let bat_present = bat_name.is_some();
    let bat_text = format!("{}%", data.battery.percent.clamp(0, 100));
    let bat_text_w = if bat_present {
        painter.text_width(&bat_text, 12.0)
    } else {
        0.0
    };
    let bat_w = if bat_present {
        18.0 + 4.0 + bat_text_w
    } else {
        0.0
    };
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
    let mut right_items = [(0.0f32, 0u8, 0.0f32); 4];
    let mut right_len = 0usize;
    if data.vis_visible {
        right_items[right_len] = (vis_w, 0, 8.0);
        right_len += 1;
    }
    right_items[right_len] = (tray_w, 1, 8.0);
    right_len += 1;
    right_items[right_len] = (lang_w, 2, 8.0);
    right_len += 1;
    right_items[right_len] = (qs_w, 3, 2.0);
    right_len += 1;
    let mut total_w = 0.0f32;
    for (i, (w, _, gap)) in right_items[..right_len].iter().enumerate() {
        if i > 0 {
            total_w += *gap;
        }
        total_w += *w;
    }
    let mut rx = width - total_w;
    for (idx, (item_w, kind, gap)) in right_items[..right_len].iter().enumerate() {
        if idx > 0 {
            rx += *gap;
        }
        if *kind == 0 {
            if visible(rx, rx + *item_w) {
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
                    vis_points,
                );
                layout.vis_rect = Some((rx, 0.0, *item_w, height));
                layout.hits.push(HitBox {
                    kind: HitKind::Visualizer,
                    x: rx,
                    y: 0.0,
                    w: *item_w,
                    h: height,
                });
            }
        } else if *kind == 1 {
            let mut tx = rx;
            let tray_icon = even(16.0, bar_s);
            for entry in data.tray.iter() {
                if visible(tx, tx + 18.0) {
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
                }
                tx += 18.0 + 8.0;
            }
        } else if *kind == 2 {
            if visible(rx, rx + *item_w) {
                let lang_hover = hover == Some(&HitKind::Language);
                if lang_hover {
                    painter.fill_rrect(
                        rx,
                        pill_y,
                        *item_w,
                        pill_h,
                        theme.shape_full(),
                        theme.fg,
                    );
                }
                let lang_color = if lang_hover { theme.bg } else { theme.fg };
                painter.draw_text_centered(
                    &language,
                    rx + *item_w / 2.0,
                    tile_cy,
                    12.0,
                    lang_color,
                );
                layout.hits.push(HitBox {
                    kind: HitKind::Language,
                    x: rx,
                    y: pill_y,
                    w: *item_w,
                    h: pill_h,
                });
            }
        } else if visible(rx, rx + *item_w) {
            let qs_hover = hover == Some(&HitKind::Quick);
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
            if let Some(bat_name) = bat_name.as_deref() {
                let battery_color = if qs_hover {
                    audio_color
                } else {
                    battery_tone(theme, data.battery, audio_color)
                };
                let bat_x = row_x + 18.0 + 8.0 + 18.0 + 8.0;
                painter.draw_material_icon(
                    bat_name,
                    bat_x + 9.0,
                    tile_cy,
                    18.0,
                    battery_color,
                );
                painter.draw_text_left(
                    &bat_text,
                    bat_x + 18.0 + 4.0,
                    tile_cy,
                    12.0,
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

fn bar_clock_text_width(fonts: &Fonts, text: &str, size: f32, scale: f32) -> f32 {
    let px = size * scale;
    let mut width = 0.0;
    for ch in text.chars() {
        if let Some(glyph) = fonts.glyph(false, ch, px) {
            width += glyph.advance;
        }
    }
    width / scale
}

fn bar_clock_geometry(
    fonts: &Fonts,
    state: &DaemonState,
    clock_text: &str,
    width: f32,
    height: f32,
    scale: f32,
) -> (f32, f32, f32, f32, f32, f32, f32) {
    let bar_s = scale.max(0.01);
    let mid_y = height / 2.0;
    let tile_cy = snap(mid_y, bar_s);
    let clock_w = bar_clock_text_width(fonts, clock_text, 12.0, scale);
    let has_dot = state.notif_count > 0;
    let dot_size = even(6.0, bar_s);
    let row_w = clock_w + if has_dot { 8.0 + dot_size } else { 0.0 };
    let pill_w = even(row_w + 14.0, bar_s);
    let pill_h = even(22.0, bar_s);
    let pill_x = (width - pill_w) / 2.0;
    let pill_y = tile_cy - pill_h / 2.0;
    (pill_x, pill_y, pill_w, pill_h, tile_cy, row_w, dot_size)
}

fn draw_bar_clock_segment(
    painter: &mut Painter<'_>,
    fonts: &Fonts,
    state: &DaemonState,
    clock_text: &str,
    width: f32,
    height: f32,
    scale: f32,
    hover: Option<&HitKind>,
) -> (HitBox, (f32, f32, f32, f32)) {
    let (pill_x, pill_y, pill_w, pill_h, tile_cy, row_w, dot_size) =
        bar_clock_geometry(fonts, state, clock_text, width, height, scale);
    let bar_s = scale.max(0.01);
    let theme = &state.theme;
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
    if state.notif_count > 0 {
        let dot_x = snap(content_x + drawn_w + 8.0, bar_s);
        let dot_y = tile_cy - dot_size / 2.0;
        painter.fill_rrect(dot_x, dot_y, dot_size, dot_size, theme.shape_full(), clock_color);
    }
    let hit = HitBox {
        kind: HitKind::Clock,
        x: pill_x,
        y: pill_y,
        w: pill_w,
        h: pill_h,
    };
    let patch = (pill_x - 4.0, 0.0, pill_w + 8.0, height);
    (hit, patch)
}

pub fn bar_clock_patch_rect(
    fonts: &Fonts,
    state: &DaemonState,
    clock_text: &str,
    width: f32,
    height: f32,
    scale: f32,
) -> (f32, f32, f32, f32) {
    let (pill_x, _, pill_w, _, _, _, _) =
        bar_clock_geometry(fonts, state, clock_text, width, height, scale);
    (pill_x - 4.0, 0.0, pill_w + 8.0, height)
}

pub fn draw_bar_clock_patch(
    data: &BarData<'_>,
    fonts: &Fonts,
    icons: &mut IconCache,
    width: f32,
    height: f32,
    scale: f32,
    hover: Option<&HitKind>,
    px_x0: u32,
    patch_w: u32,
    reuse: Option<Pixmap>,
) -> (Pixmap, HitBox, (f32, f32, f32, f32)) {
    let ph = (height * scale).round().max(1.0) as u32;
    let mut pixmap = match reuse {
        Some(pixmap) if pixmap.width() == patch_w && pixmap.height() == ph => pixmap,
        _ => Pixmap::new(patch_w, ph).unwrap_or_else(|| Pixmap::new(1, 1).unwrap()),
    };
    pixmap.fill(tiny_skia::Color::TRANSPARENT);
    let mut painter = Painter::new_on_existing(pixmap, scale, fonts, icons);
    painter.fill_rect(0.0, 0.0, width, height, data.state.theme.bar_bg());
    painter.set_offset_px(-(px_x0 as f32), 0.0);
    let (hit, rect) = draw_bar_clock_segment(
        &mut painter,
        fonts,
        data.state,
        data.clock_text,
        width,
        height,
        scale,
        hover,
    );
    (painter.into_pixmap(), hit, rect)
}

pub fn draw_visualizer_region(
    data: &BarData<'_>,
    fonts: &Fonts,
    icons: &mut IconCache,
    scratch: Pixmap,
    x: f32,
    width: f32,
    height: f32,
    scale: f32,
    px_x0: u32,
    px_w: u32,
    vis_points: &mut Vec<(f32, f32)>,
) -> Pixmap {
    let ph = scratch.height();
    let mut painter = Painter::new_on_existing(scratch, scale, fonts, icons);
    painter.fill_rect_px(
        px_x0 as f32,
        0.0,
        px_w as f32,
        ph as f32,
        data.state.theme.bar_bg(),
    );
    draw_visualizer(
        &mut painter,
        data.vis,
        data.vis_levels,
        data.vis_wave,
        x,
        0.0,
        width,
        height,
        data.state.theme.fg,
        vis_points,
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
    points: &mut Vec<(f32, f32)>,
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
            let window = wave_window(wave_history, width);
            if window.len() < 2 {
                return;
            }
            let scale = painter.scale();
            let width_px = (settings.thickness.max(1) as f32 * scale).round().max(1.0);
            let half = width_px / scale * 0.5;
            let span_x = (width - 2.0 * half).max(0.0);
            let span_y = (height - 2.0 * half).max(0.0);
            let count = window.len();
            points.clear();
            points.reserve(count);
            for (j, &raw) in window.iter().enumerate() {
                let px = x + half + (j as f32 / (count - 1) as f32) * span_x;
                let value = if raw.is_finite() {
                    raw.clamp(0.0, 100.0) as f32
                } else {
                    0.0
                };
                let py = y + half + (1.0 - value / 100.0) * span_y;
                points.push((px, py));
            }
            painter.stroke_polyline_wave(points, settings.thickness.max(1) as f32, color);
        }
        VisMode::Oscilloscope => {
            let m = levels.len() / 2;
            points.clear();
            points.reserve(m);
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
                points.push((
                    x + vx / 100.0 * width,
                    y + height - vy / 100.0 * height,
                ));
            }
            painter.stroke_polyline(points.as_slice(), settings.thickness.max(1) as f32, color);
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
        let mut p = Painter::new_on_existing(content, s, fonts, icons);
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
    let mut painter = Painter::new_on_existing(pixmap, s, fonts, icons);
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
        (Fonts::load(), IconCache::new())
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
    fn volume_icons_are_centered() {
        let (fonts, mut icons) = painter_setup();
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
            let mut max_x = 0u32;
            for y in 0..40u32 {
                for x in 0..40u32 {
                    if pix.pixel(x, y).unwrap().alpha() > 0 {
                        min_x = min_x.min(x);
                        max_x = max_x.max(x);
                    }
                }
            }
            assert!(min_x < max_x + 1);
            let center = (min_x + max_x) as f32 / 2.0;
            assert!((center - 19.5).abs() <= 1.5, "{name}: {min_x}..{max_x}");
        }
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
