use std::rc::Rc;

use tiny_skia::{
    FillRule, FilterQuality, LineCap, LineJoin, Mask, Paint, PathBuilder, Pixmap, PixmapMut,
    PixmapPaint, Rect, Stroke, Transform,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Nearest,
    Bilinear,
}

#[derive(Clone)]
pub enum Command {
    ClipPush {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        round_x: f32,
        round_y: f32,
        round_w: f32,
        round_h: f32,
        round_radius: f32,
    },
    ClipPop,
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: [u8; 4],
    },
    RRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: [u8; 4],
    },
    RRectStroke {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        width: f32,
        color: [u8; 4],
    },
    CircleClip {
        clip_x: f32,
        clip_y: f32,
        clip_w: f32,
        clip_h: f32,
        clip_radius: f32,
        cx: f32,
        cy: f32,
        radius: f32,
        color: [u8; 4],
    },
    Segment {
        ax: f32,
        ay: f32,
        bx: f32,
        by: f32,
        width: f32,
        color: [u8; 4],
        round_cap: bool,
    },
    Glyph {
        x: i32,
        y: i32,
        w: u32,
        h: u32,
        data: Rc<[u8]>,
        color: [u8; 4],
    },
    Pixmap {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        pixmap: Rc<Pixmap>,
        opacity: f32,
        filter: Filter,
    },
    Texture {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        pixmap: Rc<Pixmap>,
        key: TextureKey,
        opacity: f32,
        filter: Filter,
    },
    Liquid {
        active: Rc<Pixmap>,
        previous: Rc<Pixmap>,
        viewport: [f32; 2],
        ratios: [f32; 2],
        cosines: [f32; 3],
        sines: [f32; 3],
        crossfade: f32,
        background: [u8; 4],
        light: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextureKey {
    pub id: u64,
    pub revision: u64,
}

#[derive(Clone)]
pub struct Scene {
    pub commands: Vec<Command>,
}

fn liquid_sample(tex: &Pixmap, uv: (f32, f32)) -> [f32; 4] {
    let w = tex.width();
    let h = tex.height();
    if w == 0 || h == 0 {
        return [0.0; 4];
    }
    let u = ((uv.0 * 128.0 + 48.0) / 224.0).clamp(0.0, 1.0);
    let v = ((uv.1 * 128.0 + 48.0) / 224.0).clamp(0.0, 1.0);
    let fx = u * w as f32 - 0.5;
    let fy = v * h as f32 - 0.5;
    let x0 = fx.floor().max(0.0).min((w - 1) as f32) as u32;
    let y0 = fy.floor().max(0.0).min((h - 1) as f32) as u32;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = (fx - x0 as f32).clamp(0.0, 1.0);
    let ty = (fy - y0 as f32).clamp(0.0, 1.0);
    let data = tex.data();
    let px = |x: u32, y: u32| -> [f32; 4] {
        let idx = ((y * w + x) * 4) as usize;
        if idx + 4 > data.len() {
            return [0.0; 4];
        }
        [
            data[idx] as f32 / 255.0,
            data[idx + 1] as f32 / 255.0,
            data[idx + 2] as f32 / 255.0,
            data[idx + 3] as f32 / 255.0,
        ]
    };
    let c00 = px(x0, y0);
    let c10 = px(x1, y0);
    let c01 = px(x0, y1);
    let c11 = px(x1, y1);
    let mut out = [0.0; 4];
    for i in 0..4 {
        let top = c00[i] + (c10[i] - c00[i]) * tx;
        let bottom = c01[i] + (c11[i] - c01[i]) * tx;
        out[i] = top + (bottom - top) * ty;
    }
    out
}

fn liquid_over(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let inv = 1.0 - a[3];
    [
        a[0] + b[0] * inv,
        a[1] + b[1] * inv,
        a[2] + b[2] * inv,
        a[3] + b[3] * inv,
    ]
}

fn liquid_unrotate(x: f32, y: f32, c: f32, s: f32) -> (f32, f32) {
    (c * x + s * y, -s * x + c * y)
}

#[allow(clippy::too_many_arguments)]
fn liquid_layers(
    active: &Pixmap,
    previous: &Pixmap,
    p: (f32, f32),
    viewport: [f32; 2],
    ratio: f32,
    old: bool,
    alpha: f32,
    cos: [f32; 3],
    sin: [f32; 3],
) -> [f32; 4] {
    if alpha <= 0.0 {
        return [0.0; 4];
    }
    let d = viewport[0].max(viewport[1]) * 1.3;
    let pivot = d * 0.5;
    let ox = (viewport[0] - d) * 0.5;
    let oy = (viewport[1] - d) * 0.5;
    let dw = d * ratio;
    let dh = d;
    let tex = if old { previous } else { active };
    let sample = |ux: f32, uy: f32| -> [f32; 4] {
        let c = liquid_sample(tex, (ux, uy));
        [c[0] * alpha, c[1] * alpha, c[2] * alpha, c[3] * alpha]
    };
    let (ax, ay) = liquid_unrotate(p.0 - ox - pivot, p.1 - oy - pivot, cos[0], sin[0]);
    let a = sample((ax + pivot) / dw, (ay + pivot) / dh);
    let bx0 = p.0 - ox + viewport[0] * 0.95 - pivot;
    let by0 = p.1 - oy + viewport[1] * 0.7 - pivot;
    let (bx, by) = liquid_unrotate(bx0, by0, cos[1], sin[1]);
    let b = sample((bx + pivot) / dw, (by + pivot) / dh);
    let (qx, qy) = liquid_unrotate(
        p.0 - viewport[0] * 0.5,
        p.1 - viewport[1] * 0.5,
        cos[2],
        sin[2],
    );
    let cx0 = qx + viewport[0] * 0.5 - ox + viewport[0] * 0.5 - pivot;
    let cy0 = qy + viewport[1] * 0.5 - oy - viewport[1] * 0.7 - pivot;
    let (cx, cy) = liquid_unrotate(cx0, cy0, cos[2], sin[2]);
    let c = sample((cx + pivot) / dw, (cy + pivot) / dh);
    let first_over_second = [
        b[0] + a[0] * (1.0 - b[3]),
        b[1] + a[1] * (1.0 - b[3]),
        b[2] + a[2] * (1.0 - b[3]),
        b[3] + a[3] * (1.0 - b[3]),
    ];
    let inv = 1.0 - c[3];
    [
        c[0] + first_over_second[0] * inv,
        c[1] + first_over_second[1] * inv,
        c[2] + first_over_second[2] * inv,
        c[3] + first_over_second[3] * inv,
    ]
}

#[allow(clippy::too_many_arguments)]
fn render_liquid_cpu(
    pixmap: &mut Pixmap,
    active: &Pixmap,
    previous: &Pixmap,
    viewport: [f32; 2],
    ratios: [f32; 2],
    cos: [f32; 3],
    sin: [f32; 3],
    crossfade: f32,
    background: [u8; 4],
    light: bool,
    clip_rect: Option<[f32; 4]>,
    clip_mask: Option<&Mask>,
) {
    let w = pixmap.width();
    let h = pixmap.height();
    if w == 0 || h == 0 {
        return;
    }
    let mut x0 = 0i32;
    let mut y0 = 0i32;
    let mut x1 = w as i32;
    let mut y1 = h as i32;
    if let Some(c) = clip_rect {
        x0 = x0.max(c[0].ceil() as i32);
        y0 = y0.max(c[1].ceil() as i32);
        x1 = x1.min(c[2].floor() as i32);
        y1 = y1.min(c[3].floor() as i32);
    }
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let bg = [
        background[0] as f32 / 255.0,
        background[1] as f32 / 255.0,
        background[2] as f32 / 255.0,
        1.0,
    ];
    let dark = [0.0, 0.0, 0.0, 128.0 / 255.0];
    let tint = 13.0 / 255.0;
    let tint_v = [tint, tint, tint, tint];
    let white = [1.0, 1.0, 1.0, 0.6];
    let mask_data = clip_mask.map(|mask| mask.data());
    let data = pixmap.data_mut();
    for y in y0..y1 {
        for x in x0..x1 {
            let idx = ((y as u32 * w + x as u32) * 4) as usize;
            let cov = match mask_data {
                Some(mask) => mask.get(idx / 4).copied().unwrap_or(0) as f32 / 255.0,
                None => 1.0,
            };
            if cov <= 0.0 {
                continue;
            }
            let ux = (x as f32 + 0.5) / w as f32;
            let uy = (y as f32 + 0.5) / h as f32;
            let mut p = (ux * viewport[0], uy * viewport[1]);
            p = (
                (p.0 - viewport[0] * 0.5) / 1.3 + viewport[0] * 0.5,
                (p.1 - viewport[1] * 0.5) / 1.3 + viewport[1] * 0.5,
            );
            let mut color = liquid_layers(
                active,
                previous,
                p,
                viewport,
                ratios[0],
                false,
                crossfade,
                cos,
                sin,
            );
            if crossfade < 1.0 {
                let old = liquid_layers(
                    active,
                    previous,
                    p,
                    viewport,
                    ratios[1],
                    true,
                    1.0 - crossfade,
                    cos,
                    sin,
                );
                color = liquid_over(color, old);
            }
            color = liquid_over(dark, color);
            color = liquid_over(tint_v, color);
            color = liquid_over(color, bg);
            if light {
                color = liquid_over(white, color);
            }
            let inv = 1.0 - cov;
            for i in 0..3 {
                let src = color[i].clamp(0.0, 1.0);
                let dst = data[idx + i] as f32 / 255.0;
                data[idx + i] = ((src * cov + dst * inv).clamp(0.0, 1.0) * 255.0).round() as u8;
            }
            let dst_a = data[idx + 3] as f32 / 255.0;
            data[idx + 3] = ((cov + dst_a * inv).clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
}

const ARC_KAPPA: f32 = 0.5522847498;

pub(crate) fn rrect_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<tiny_skia::Path> {
    let r = radius.max(0.0).min(w / 2.0).min(h / 2.0);
    let mut pb = PathBuilder::new();
    if r <= 0.01 {
        let rect = Rect::from_xywh(x, y, w, h)?;
        pb.push_rect(rect);
        return pb.finish();
    }
    let k = r * (1.0 - ARC_KAPPA);
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - k, y, x + w, y + k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - k, x + w - k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + k, y + h, x, y + h - k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + k, x + k, y, x + r, y);
    pb.close();
    pb.finish()
}

impl Scene {
    pub fn new() -> Self {
        Scene {
            commands: Vec::new(),
        }
    }

    fn paint(color: [u8; 4]) -> Paint<'static> {
        let mut paint = Paint::default();
        paint.anti_alias = true;
        paint.set_color_rgba8(color[0], color[1], color[2], color[3]);
        paint
    }

    fn blend_glyph(
        pixmap: &mut Pixmap,
        metrics: (u32, u32),
        bitmap: &[u8],
        gx: i32,
        gy: i32,
        color: [u8; 4],
        clip: Option<[f32; 4]>,
        clip_mask: Option<&Mask>,
    ) {
        let (mw, mh) = metrics;
        if color[3] == 0 || mw == 0 || mh == 0 {
            return;
        }
        let pw = pixmap.width() as i32;
        let ph = pixmap.height() as i32;
        let (cx0, cy0, cx1, cy1) = match clip {
            Some(c) => (
                c[0].ceil() as i32,
                c[1].ceil() as i32,
                c[2].floor() as i32,
                c[3].floor() as i32,
            ),
            None => (0, 0, pw, ph),
        };
        let x0 = gx.max(0).max(cx0);
        let y0 = gy.max(0).max(cy0);
        let x1 = (gx + mw as i32).min(pw).min(cx1);
        let y1 = (gy + mh as i32).min(ph).min(cy1);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let mask_data = clip_mask.map(|mask| mask.data());
        let data = pixmap.data_mut();
        let cr = color[0] as u32;
        let cg = color[1] as u32;
        let cb = color[2] as u32;
        let ca = color[3] as u32;
        for py in y0..y1 {
            let row = (py - gy) as usize;
            let src_row = &bitmap[row * mw as usize..(row + 1) * mw as usize];
            for px in x0..x1 {
                let col = (px - gx) as usize;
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

    pub fn render_cpu(&self, pixmap: &mut Pixmap) {
        let pw_full = pixmap.width();
        let ph_full = pixmap.height();
        let mut clip_rects: Vec<[f32; 4]> = Vec::new();
        let mut clip_masks: Vec<Option<Mask>> = Vec::new();
        for command in &self.commands {
            if let Command::ClipPush {
                x,
                y,
                w,
                h,
                round_x,
                round_y,
                round_w,
                round_h,
                round_radius,
            } = command
            {
                let mut rect = [*x, *y, *x + *w, *y + *h];
                if let Some(parent) = clip_rects.last() {
                    rect[0] = rect[0].max(parent[0]);
                    rect[1] = rect[1].max(parent[1]);
                    rect[2] = rect[2].min(parent[2]);
                    rect[3] = rect[3].min(parent[3]);
                }
                clip_rects.push(rect);
                let parent_none = matches!(clip_masks.last(), Some(None));
                let parent_mask = clip_masks.last().and_then(|mask| mask.as_ref());
                let mask = if !parent_none && rect[2] > rect[0] && rect[3] > rect[1] {
                    Mask::new(pw_full, ph_full).map(|mut m| {
                        if let Some(r) =
                            Rect::from_xywh(rect[0], rect[1], rect[2] - rect[0], rect[3] - rect[1])
                        {
                            let path = PathBuilder::from_rect(r);
                            m.fill_path(&path, FillRule::Winding, false, Transform::identity());
                        }
                        if *round_radius > 0.0 && *round_w > 0.0 && *round_h > 0.0 {
                            if let Some(path) =
                                rrect_path(*round_x, *round_y, *round_w, *round_h, *round_radius)
                            {
                                m.intersect_path(&path, FillRule::Winding, true, Transform::identity());
                            }
                        }
                        if let Some(parent) = parent_mask {
                            for (a, b) in m.data_mut().iter_mut().zip(parent.data().iter()) {
                                *a = ((*a as u32 * *b as u32 + 127) / 255) as u8;
                            }
                        }
                        m
                    })
                } else {
                    None
                };
                clip_masks.push(mask);
                continue;
            }
            if matches!(command, Command::ClipPop) {
                clip_rects.pop();
                clip_masks.pop();
                continue;
            }
            if matches!(clip_masks.last(), Some(None)) {
                continue;
            }
            let clip_mask = clip_masks.last().and_then(|mask| mask.as_ref());
            let clip_rect = clip_rects.last().copied();
            match command {
                Command::ClipPush { .. } | Command::ClipPop => {}
                Command::Rect { x, y, w, h, color } => {
                    if color[3] == 0 || *w <= 0.0 || *h <= 0.0 {
                        continue;
                    }
                    let Some(rect) = Rect::from_xywh(*x, *y, *w, *h) else {
                        continue;
                    };
                    pixmap
                        .as_mut()
                        .fill_rect(rect, &Self::paint(*color), Transform::identity(), clip_mask);
                }
                Command::RRect {
                    x,
                    y,
                    w,
                    h,
                    radius,
                    color,
                } => {
                    if color[3] == 0 || *w <= 0.0 || *h <= 0.0 {
                        continue;
                    }
                    let Some(path) = rrect_path(*x, *y, *w, *h, *radius) else {
                        continue;
                    };
                    pixmap.as_mut().fill_path(
                        &path,
                        &Self::paint(*color),
                        FillRule::Winding,
                        Transform::identity(),
                        clip_mask,
                    );
                }
                Command::RRectStroke {
                    x,
                    y,
                    w,
                    h,
                    radius,
                    width,
                    color,
                } => {
                    if color[3] == 0 || *w <= 0.0 || *h <= 0.0 || *width <= 0.0 || *width >= *w || *width >= *h {
                        continue;
                    }
                    let inset = *width / 2.0;
                    let Some(path) =
                        rrect_path(*x + inset, *y + inset, *w - *width, *h - *width, *radius - inset)
                    else {
                        continue;
                    };
                    let stroke = Stroke {
                        width: *width,
                        ..Default::default()
                    };
                    pixmap.as_mut().stroke_path(
                        &path,
                        &Self::paint(*color),
                        &stroke,
                        Transform::identity(),
                        clip_mask,
                    );
                }
                Command::CircleClip {
                    clip_x,
                    clip_y,
                    clip_w,
                    clip_h,
                    clip_radius,
                    cx,
                    cy,
                    radius,
                    color,
                } => {
                    if color[3] == 0 || *radius <= 0.0 || *clip_w <= 0.0 || *clip_h <= 0.0 {
                        continue;
                    }
                    let pw = pixmap.width() as i32;
                    let ph = pixmap.height() as i32;
                    let mut bx0 = (cx - radius - 1.0)
                        .floor()
                        .max(clip_x.floor())
                        .max(0.0) as i32;
                    let mut by0 = (cy - radius - 1.0)
                        .floor()
                        .max(clip_y.floor())
                        .max(0.0) as i32;
                    let mut bx1 = (cx + radius + 1.0)
                        .ceil()
                        .min((clip_x + clip_w).ceil())
                        .min(pw as f32) as i32;
                    let mut by1 = (cy + radius + 1.0)
                        .ceil()
                        .min((clip_y + clip_h).ceil())
                        .min(ph as f32) as i32;
                    if let Some(c) = clip_rect {
                        bx0 = bx0.max(c[0].ceil() as i32);
                        by0 = by0.max(c[1].ceil() as i32);
                        bx1 = bx1.min(c[2].floor() as i32);
                        by1 = by1.min(c[3].floor() as i32);
                    }
                    if bx0 >= bx1 || by0 >= by1 {
                        continue;
                    }
                    let bw = (bx1 - bx0) as u32;
                    let bh = (by1 - by0) as u32;
                    let Some(mut tmp) = Pixmap::new(bw, bh) else {
                        continue;
                    };
                    let ox = bx0 as f32;
                    let oy = by0 as f32;
                    let r = clip_radius
                        .max(0.0)
                        .min(*clip_w / 2.0)
                        .min(*clip_h / 2.0);
                    let lx = *clip_x - ox;
                    let ly = *clip_y - oy;
                    let Some(clip_path) = rrect_path(lx, ly, *clip_w, *clip_h, r) else {
                        continue;
                    };
                    let Some(mut mask) = Mask::new(bw, bh) else {
                        continue;
                    };
                    mask.fill_path(&clip_path, FillRule::Winding, true, Transform::identity());
                    let mut circle = PathBuilder::new();
                    circle.push_circle(*cx - ox, *cy - oy, *radius);
                    let Some(circle_path) = circle.finish() else {
                        continue;
                    };
                    tmp.as_mut().fill_path(
                        &circle_path,
                        &Self::paint(*color),
                        FillRule::Winding,
                        Transform::identity(),
                        Some(&mask),
                    );
                    let full_w = pixmap.width();
                    let full_h = pixmap.height();
                    let Some(mut canvas) = PixmapMut::from_bytes(pixmap.data_mut(), full_w, full_h)
                    else {
                        continue;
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
                        clip_mask,
                    );
                }
                Command::Segment {
                    ax,
                    ay,
                    bx,
                    by,
                    width,
                    color,
                    round_cap,
                } => {
                    if color[3] == 0 || *width <= 0.0 {
                        continue;
                    }
                    let mut pb = PathBuilder::new();
                    pb.move_to(*ax, *ay);
                    pb.line_to(*bx, *by);
                    let Some(path) = pb.finish() else {
                        continue;
                    };
                    let stroke = Stroke {
                        width: *width,
                        line_cap: if *round_cap { LineCap::Round } else { LineCap::Square },
                        line_join: LineJoin::Round,
                        ..Default::default()
                    };
                    pixmap.as_mut().stroke_path(
                        &path,
                        &Self::paint(*color),
                        &stroke,
                        Transform::identity(),
                        clip_mask,
                    );
                }
                Command::Glyph {
                    x,
                    y,
                    w,
                    h,
                    data,
                    color,
                } => {
                    Self::blend_glyph(
                        pixmap, (*w, *h), &data[..], *x, *y, *color, clip_rect, clip_mask,
                    );
                }
                Command::Liquid {
                    active,
                    previous,
                    viewport,
                    ratios,
                    cosines,
                    sines,
                    crossfade,
                    background,
                    light,
                } => {
                    render_liquid_cpu(
                        pixmap,
                        active,
                        previous,
                        *viewport,
                        *ratios,
                        *cosines,
                        *sines,
                        *crossfade,
                        *background,
                        *light,
                        clip_rect,
                        clip_mask,
                    );
                }
                Command::Pixmap {
                    x,
                    y,
                    w,
                    h,
                    pixmap: source,
                    opacity,
                    filter,
                } => {
                    let source: &Pixmap = source;
                    let src_w = source.width();
                    let src_h = source.height();
                    if *opacity <= 0.0 || *w <= 0.0 || *h <= 0.0 || src_w == 0 || src_h == 0 {
                        continue;
                    }
                    let (w0, h0) = (pixmap.width(), pixmap.height());
                    let Some(mut canvas) = PixmapMut::from_bytes(pixmap.data_mut(), w0, h0) else {
                        continue;
                    };
                    let paint = PixmapPaint {
                        quality: match filter {
                            Filter::Nearest => FilterQuality::Nearest,
                            Filter::Bilinear => FilterQuality::Bilinear,
                        },
                        opacity: opacity.clamp(0.0, 1.0),
                        ..Default::default()
                    };
                    let sx = *w / src_w as f32;
                    let sy = *h / src_h as f32;
                    canvas.draw_pixmap(
                        0,
                        0,
                        source.as_ref(),
                        &paint,
                        Transform::from_row(sx, 0.0, 0.0, sy, *x, *y),
                        clip_mask,
                    );
                }
                Command::Texture {
                    x,
                    y,
                    w,
                    h,
                    pixmap: source,
                    opacity,
                    filter,
                    ..
                } => {
                    let source: &Pixmap = source;
                    let src_w = source.width();
                    let src_h = source.height();
                    if *opacity <= 0.0 || *w <= 0.0 || *h <= 0.0 || src_w == 0 || src_h == 0 {
                        continue;
                    }
                    let (w0, h0) = (pixmap.width(), pixmap.height());
                    let Some(mut canvas) = PixmapMut::from_bytes(pixmap.data_mut(), w0, h0) else {
                        continue;
                    };
                    let paint = PixmapPaint {
                        quality: match filter {
                            Filter::Nearest => FilterQuality::Nearest,
                            Filter::Bilinear => FilterQuality::Bilinear,
                        },
                        opacity: opacity.clamp(0.0, 1.0),
                        ..Default::default()
                    };
                    let sx = *w / src_w as f32;
                    let sy = *h / src_h as f32;
                    canvas.draw_pixmap(
                        0,
                        0,
                        source.as_ref(),
                        &paint,
                        Transform::from_row(sx, 0.0, 0.0, sy, *x, *y),
                        clip_mask,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use tiny_skia::{Color, IntSize};

    use super::*;

    fn solid_premul(w: u32, h: u32, rgba: [u8; 4]) -> Pixmap {
        let mut data = vec![0u8; (w * h * 4) as usize];
        for px in data.chunks_exact_mut(4) {
            px.copy_from_slice(&rgba);
        }
        let size = IntSize::from_wh(w, h).unwrap();
        Pixmap::from_vec(data, size).unwrap()
    }

    fn pixel(pixmap: &Pixmap, x: u32, y: u32) -> [u8; 4] {
        let idx = ((y * pixmap.width() + x) * 4) as usize;
        let data = pixmap.data();
        [data[idx], data[idx + 1], data[idx + 2], data[idx + 3]]
    }

    fn over(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
        let mut out = [0.0; 4];
        for i in 0..4 {
            out[i] = a[i] + b[i] * (1.0 - a[3]);
        }
        out
    }

    fn uniform_layer(sample: [f32; 4], alpha: f32) -> [f32; 4] {
        let mut scaled = [0.0; 4];
        for i in 0..4 {
            scaled[i] = sample[i] * alpha;
        }
        let mut inner = [0.0; 4];
        for i in 0..4 {
            inner[i] = scaled[i] + scaled[i] * (1.0 - scaled[3]);
        }
        let mut out = [0.0; 4];
        for i in 0..4 {
            out[i] = scaled[i] + inner[i] * (1.0 - scaled[3]);
        }
        out
    }

    fn reference_pixel(
        active: [u8; 4],
        previous: [u8; 4],
        crossfade: f32,
        background: [u8; 4],
        light: bool,
    ) -> [u8; 4] {
        let to_f = |c: [u8; 4]| {
            [
                c[0] as f32 / 255.0,
                c[1] as f32 / 255.0,
                c[2] as f32 / 255.0,
                c[3] as f32 / 255.0,
            ]
        };
        let mut color = uniform_layer(to_f(active), crossfade);
        if crossfade < 1.0 {
            color = over(color, uniform_layer(to_f(previous), 1.0 - crossfade));
        }
        color = over([0.0, 0.0, 0.0, 128.0 / 255.0], color);
        let tint = 13.0 / 255.0;
        color = over([tint, tint, tint, tint], color);
        color = over(color, [to_f(background)[0], to_f(background)[1], to_f(background)[2], 1.0]);
        if light {
            color = over([1.0, 1.0, 1.0, 0.6], color);
        }
        let mut out = [0u8; 4];
        for i in 0..3 {
            out[i] = (color[i].clamp(0.0, 1.0) * 255.0).round() as u8;
        }
        out[3] = 255;
        out
    }

    #[test]
    fn liquid_cpu_clips_and_blends_parity() {
        let active = solid_premul(224, 224, [128, 0, 0, 128]);
        let previous = solid_premul(224, 224, [0, 0, 255, 255]);
        let mut pixmap = Pixmap::new(8, 8).unwrap();
        pixmap.fill(Color::from_rgba8(10, 20, 30, 255));
        let scene = Scene {
            commands: vec![
                Command::ClipPush {
                    x: 2.0,
                    y: 2.0,
                    w: 4.0,
                    h: 4.0,
                    round_x: 0.0,
                    round_y: 0.0,
                    round_w: 0.0,
                    round_h: 0.0,
                    round_radius: 0.0,
                },
                Command::Liquid {
                    active: Rc::new(active),
                    previous: Rc::new(previous),
                    viewport: [8.0, 8.0],
                    ratios: [1.0, 1.0],
                    cosines: [1.0, 1.0, 1.0],
                    sines: [0.0, 0.0, 0.0],
                    crossfade: 0.5,
                    background: [10, 20, 30, 255],
                    light: false,
                },
                Command::ClipPop,
            ],
        };
        scene.render_cpu(&mut pixmap);
        assert_eq!(pixel(&pixmap, 1, 1), [10, 20, 30, 255]);
        assert_eq!(pixel(&pixmap, 2, 2), pixel(&pixmap, 4, 4));
        assert_eq!(pixel(&pixmap, 5, 5), pixel(&pixmap, 4, 4));
        assert_eq!(pixel(&pixmap, 6, 6), [10, 20, 30, 255]);
        let expected = reference_pixel(
            [128, 0, 0, 128],
            [0, 0, 255, 255],
            0.5,
            [10, 20, 30, 255],
            false,
        );
        let got = pixel(&pixmap, 4, 4);
        for i in 0..4 {
            assert!((got[i] as i32 - expected[i] as i32).abs() <= 1, "got {:?} expected {:?}", got, expected);
        }
    }

    #[test]
    fn liquid_cpu_rounded_clip_leaves_corners_untouched() {
        let active = solid_premul(224, 224, [255, 0, 0, 255]);
        let previous = solid_premul(224, 224, [255, 0, 0, 255]);
        let mut pixmap = Pixmap::new(16, 16).unwrap();
        pixmap.fill(Color::from_rgba8(1, 2, 3, 255));
        let scene = Scene {
            commands: vec![
                Command::ClipPush {
                    x: 0.0,
                    y: 0.0,
                    w: 16.0,
                    h: 16.0,
                    round_x: 0.0,
                    round_y: 0.0,
                    round_w: 16.0,
                    round_h: 16.0,
                    round_radius: 6.0,
                },
                Command::Liquid {
                    active: Rc::new(active),
                    previous: Rc::new(previous),
                    viewport: [16.0, 16.0],
                    ratios: [1.0, 1.0],
                    cosines: [1.0, 1.0, 1.0],
                    sines: [0.0, 0.0, 0.0],
                    crossfade: 1.0,
                    background: [0, 0, 0, 255],
                    light: false,
                },
                Command::ClipPop,
            ],
        };
        scene.render_cpu(&mut pixmap);
        assert_eq!(pixel(&pixmap, 0, 0), [1, 2, 3, 255]);
        assert_eq!(pixel(&pixmap, 15, 15), [1, 2, 3, 255]);
        let center = pixel(&pixmap, 8, 8);
        assert_ne!(center, [1, 2, 3, 255]);
        assert!(center[0] > center[1] && center[1] == center[2]);
        let expected = reference_pixel(
            [255, 0, 0, 255],
            [255, 0, 0, 255],
            1.0,
            [0, 0, 0, 255],
            false,
        );
        for i in 0..4 {
            assert!((center[i] as i32 - expected[i] as i32).abs() <= 1, "got {:?} expected {:?}", center, expected);
        }
    }

    #[test]
    fn liquid_cpu_light_mode_wash_matches_reference() {
        let active = solid_premul(224, 224, [200, 100, 50, 255]);
        let previous = solid_premul(224, 224, [200, 100, 50, 255]);
        let mut pixmap = Pixmap::new(4, 4).unwrap();
        let scene = Scene {
            commands: vec![Command::Liquid {
                active: Rc::new(active),
                previous: Rc::new(previous),
                viewport: [4.0, 4.0],
                ratios: [1.0, 1.0],
                cosines: [1.0, 1.0, 1.0],
                sines: [0.0, 0.0, 0.0],
                crossfade: 1.0,
                background: [240, 240, 240, 255],
                light: true,
            }],
        };
        scene.render_cpu(&mut pixmap);
        let got = pixel(&pixmap, 2, 2);
        let expected = reference_pixel(
            [200, 100, 50, 255],
            [200, 100, 50, 255],
            1.0,
            [240, 240, 240, 255],
            true,
        );
        assert_eq!(got, expected);
        assert!(got[0] > 200 && got[1] > 100 && got[2] > 50);
    }
}
