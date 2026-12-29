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
}

#[derive(Clone)]
pub struct Scene {
    pub commands: Vec<Command>,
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
            }
        }
    }
}
