use std::cmp::Reverse;

use tiny_skia::Pixmap;

use super::scene::{Command, Filter, Scene};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Vertex {
    pub pos: [f32; 2],
    pub pix: [f32; 2],
    pub rect: [f32; 4],
    pub params: [f32; 4],
    pub clip: [f32; 4],
    pub circle: [f32; 4],
    pub color: [f32; 4],
    pub uv: [f32; 4],
}

pub fn vertex_bytes(vertices: &[Vertex]) -> &[u8] {
    unsafe {
        std::slice::from_raw_parts(
            vertices.as_ptr() as *const u8,
            vertices.len() * std::mem::size_of::<Vertex>(),
        )
    }
}

pub struct PreparedScene {
    pub vertices: Vec<Vertex>,
    pub atlas_w: u32,
    pub atlas_h: u32,
    pub atlas_data: Vec<u8>,
}

#[derive(Clone, Copy, Default)]
struct Placement {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

#[derive(Clone, Copy)]
enum EntryKind {
    Rgba,
    Alpha,
}

struct Entry<'a> {
    w: u32,
    h: u32,
    kind: EntryKind,
    data: &'a [u8],
}

fn next_pow2(mut value: u32) -> u32 {
    if value <= 1 {
        return 1;
    }
    value -= 1;
    let mut result = 1u32;
    let mut v = value;
    while v > 0 {
        result = result.saturating_mul(2);
        v >>= 1;
    }
    result.max(1)
}

fn set_rgba(atlas: &mut [u8], aw: u32, x: u32, y: u32, px: &[u8]) {
    let idx = ((y * aw + x) * 4) as usize;
    if idx + 4 <= atlas.len() {
        atlas[idx] = px[0];
        atlas[idx + 1] = px[1];
        atlas[idx + 2] = px[2];
        atlas[idx + 3] = px[3];
    }
}

fn get_rgba(data: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let idx = ((y * w + x) * 4) as usize;
    if idx + 4 <= data.len() {
        [data[idx], data[idx + 1], data[idx + 2], data[idx + 3]]
    } else {
        [0, 0, 0, 0]
    }
}

fn blit_rgba(atlas: &mut [u8], aw: u32, p: Placement, data: &[u8]) {
    for row in 0..p.h {
        let src_start = (row * p.w * 4) as usize;
        let src_end = src_start + (p.w * 4) as usize;
        if src_end > data.len() {
            break;
        }
        let dst_start = (((p.y + row) * aw + p.x) * 4) as usize;
        let dst_end = dst_start + (p.w * 4) as usize;
        if dst_end <= atlas.len() {
            atlas[dst_start..dst_end].copy_from_slice(&data[src_start..src_end]);
        }
    }
    for col in 0..p.w {
        let top = get_rgba(data, p.w, col, 0);
        let bottom = get_rgba(data, p.w, col, p.h.saturating_sub(1));
        set_rgba(atlas, aw, p.x + col, p.y - 1, &top);
        set_rgba(atlas, aw, p.x + col, p.y + p.h, &bottom);
    }
    for row in 0..p.h {
        let left = get_rgba(data, p.w, 0, row);
        let right = get_rgba(data, p.w, p.w.saturating_sub(1), row);
        set_rgba(atlas, aw, p.x - 1, p.y + row, &left);
        set_rgba(atlas, aw, p.x + p.w, p.y + row, &right);
    }
    let tl = get_rgba(data, p.w, 0, 0);
    let tr = get_rgba(data, p.w, p.w.saturating_sub(1), 0);
    let bl = get_rgba(data, p.w, 0, p.h.saturating_sub(1));
    let br = get_rgba(data, p.w, p.w.saturating_sub(1), p.h.saturating_sub(1));
    set_rgba(atlas, aw, p.x - 1, p.y - 1, &tl);
    set_rgba(atlas, aw, p.x + p.w, p.y - 1, &tr);
    set_rgba(atlas, aw, p.x - 1, p.y + p.h, &bl);
    set_rgba(atlas, aw, p.x + p.w, p.y + p.h, &br);
}

fn alpha_px(data: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let c = data.get((y * w + x) as usize).copied().unwrap_or(0);
    [c, c, c, c]
}

fn blit_alpha(atlas: &mut [u8], aw: u32, p: Placement, data: &[u8]) {
    for row in 0..p.h {
        for col in 0..p.w {
            let px = alpha_px(data, p.w, col, row);
            set_rgba(atlas, aw, p.x + col, p.y + row, &px);
        }
    }
    for col in 0..p.w {
        let top = alpha_px(data, p.w, col, 0);
        let bottom = alpha_px(data, p.w, col, p.h.saturating_sub(1));
        set_rgba(atlas, aw, p.x + col, p.y - 1, &top);
        set_rgba(atlas, aw, p.x + col, p.y + p.h, &bottom);
    }
    for row in 0..p.h {
        let left = alpha_px(data, p.w, 0, row);
        let right = alpha_px(data, p.w, p.w.saturating_sub(1), row);
        set_rgba(atlas, aw, p.x - 1, p.y + row, &left);
        set_rgba(atlas, aw, p.x + p.w, p.y + row, &right);
    }
    let tl = alpha_px(data, p.w, 0, 0);
    let tr = alpha_px(data, p.w, p.w.saturating_sub(1), 0);
    let bl = alpha_px(data, p.w, 0, p.h.saturating_sub(1));
    let br = alpha_px(data, p.w, p.w.saturating_sub(1), p.h.saturating_sub(1));
    set_rgba(atlas, aw, p.x - 1, p.y - 1, &tl);
    set_rgba(atlas, aw, p.x + p.w, p.y - 1, &tr);
    set_rgba(atlas, aw, p.x - 1, p.y + p.h, &bl);
    set_rgba(atlas, aw, p.x + p.w, p.y + p.h, &br);
}

fn push_quad(
    vertices: &mut Vec<Vertex>,
    mut x0: f32,
    mut y0: f32,
    mut x1: f32,
    mut y1: f32,
    target_w: f32,
    target_h: f32,
    rect: [f32; 4],
    params: [f32; 4],
    clip: [f32; 4],
    circle: [f32; 4],
    color: [u8; 4],
    uv: [f32; 4],
    clip_rect: Option<[f32; 4]>,
) {
    if let Some(c) = clip_rect {
        x0 = x0.max(c[0]);
        y0 = y0.max(c[1]);
        x1 = x1.min(c[2]);
        y1 = y1.min(c[3]);
    }
    if !(x1 > x0 && y1 > y0) || target_w <= 0.0 || target_h <= 0.0 {
        return;
    }
    let color = [
        color[0] as f32 / 255.0,
        color[1] as f32 / 255.0,
        color[2] as f32 / 255.0,
        color[3] as f32 / 255.0,
    ];
    let nx0 = x0 / target_w * 2.0 - 1.0;
    let nx1 = x1 / target_w * 2.0 - 1.0;
    let ny0 = y0 / target_h * 2.0 - 1.0;
    let ny1 = y1 / target_h * 2.0 - 1.0;
    let corners = [
        (x0, y0, nx0, ny0),
        (x1, y0, nx1, ny0),
        (x1, y1, nx1, ny1),
        (x0, y1, nx0, ny1),
    ];
    for idx in [0usize, 1, 2, 0, 2, 3] {
        let (px, py, nx, ny) = corners[idx];
        vertices.push(Vertex {
            pos: [nx, ny],
            pix: [px, py],
            rect,
            params,
            clip,
            circle,
            color,
            uv,
        });
    }
}

pub fn prepare(scene: &Scene, target: &Pixmap, max_tex: u32) -> Result<PreparedScene, String> {
    let target_w = target.width();
    let target_h = target.height();
    if target_w == 0 || target_h == 0 {
        return Err("zero target".to_string());
    }
    let mut entries: Vec<Entry> = Vec::new();
    let mut command_entries: Vec<Option<usize>> = vec![None; scene.commands.len()];
    for (idx, command) in scene.commands.iter().enumerate() {
        match command {
            Command::Glyph { w, h, data, .. } => {
                if *w == 0 || *h == 0 || data.len() < (*w * *h) as usize {
                    continue;
                }
                let entry_idx = entries.len();
                entries.push(Entry {
                    w: *w,
                    h: *h,
                    kind: EntryKind::Alpha,
                    data,
                });
                command_entries[idx] = Some(entry_idx);
            }
            Command::Pixmap {
                src_w,
                src_h,
                data,
                ..
            } => {
                if *src_w == 0 || *src_h == 0 || data.len() < (*src_w * *src_h * 4) as usize {
                    continue;
                }
                let entry_idx = entries.len();
                entries.push(Entry {
                    w: *src_w,
                    h: *src_h,
                    kind: EntryKind::Rgba,
                    data,
                });
                command_entries[idx] = Some(entry_idx);
            }
            _ => {}
        }
    }
    let mut placements = vec![Placement::default(); entries.len()];
    let (width, height, atlas_data) = if entries.is_empty() {
        (1u32, 1u32, vec![0u8; 4])
    } else {
        let mut max_w = 256u32;
        for entry in &entries {
            max_w = max_w.max(entry.w.saturating_add(2));
        }
        let width = next_pow2(max_w);
        if width > max_tex {
            return Err(format!("atlas width {} exceeds {}", width, max_tex));
        }
        let mut order: Vec<usize> = (0..entries.len()).collect();
        order.sort_by_key(|&idx| Reverse(entries[idx].h));
        let mut x = 1u32;
        let mut y = 1u32;
        let mut row_h = 0u32;
        for idx in order {
            let entry = &entries[idx];
            if x + entry.w + 1 > width {
                x = 1;
                y = y.saturating_add(row_h).saturating_add(2);
                row_h = 0;
            }
            if x + entry.w + 1 > width {
                return Err("atlas entry too wide".to_string());
            }
            placements[idx] = Placement {
                x,
                y,
                w: entry.w,
                h: entry.h,
            };
            x += entry.w + 2;
            row_h = row_h.max(entry.h);
        }
        let used_h = y.saturating_add(row_h).saturating_add(2);
        let height = next_pow2(used_h);
        if height > max_tex {
            return Err(format!("atlas height {} exceeds {}", height, max_tex));
        }
        let atlas_pixels = width as u64 * height as u64;
        if atlas_pixels > 64_000_000 {
            return Err("atlas too large".to_string());
        }
        let mut atlas_data = vec![0u8; atlas_pixels as usize * 4];
        for (idx, entry) in entries.iter().enumerate() {
            let p = placements[idx];
            match entry.kind {
                EntryKind::Rgba => blit_rgba(&mut atlas_data, width, p, entry.data),
                EntryKind::Alpha => blit_alpha(&mut atlas_data, width, p, entry.data),
            }
        }
        (width, height, atlas_data)
    };
    let aw = width as f32;
    let ah = height as f32;
    let tw = target_w as f32;
    let th = target_h as f32;
    let mut vertices = Vec::with_capacity(scene.commands.len() * 6);
    let mut clip_rect: Option<[f32; 4]> = None;
    for (idx, command) in scene.commands.iter().enumerate() {
        match command {
            Command::ClipPush { x, y, w, h } => {
                clip_rect = Some([*x, *y, *x + *w, *y + *h]);
            }
            Command::ClipPop => {
                clip_rect = None;
            }
            Command::Rect { x, y, w, h, color } => {
                push_quad(
                    &mut vertices,
                    x - 1.5,
                    y - 1.5,
                    x + w + 1.5,
                    y + h + 1.5,
                    tw,
                    th,
                    [*x, *y, *w, *h],
                    [0.0, 0.0, 0.0, 0.0],
                    [0.0; 4],
                    [0.0; 4],
                    *color,
                    [0.0; 4],
                    clip_rect,
                );
            }
            Command::RRect {
                x,
                y,
                w,
                h,
                radius,
                color,
            } => {
                push_quad(
                    &mut vertices,
                    x - 1.5,
                    y - 1.5,
                    x + w + 1.5,
                    y + h + 1.5,
                    tw,
                    th,
                    [*x, *y, *w, *h],
                    [1.0, *radius, 0.0, 0.0],
                    [0.0; 4],
                    [0.0; 4],
                    *color,
                    [0.0; 4],
                    clip_rect,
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
                if *width >= *w || *width >= *h || color[3] == 0 {
                    continue;
                }
                let m = width * 0.5 + 1.5;
                push_quad(
                    &mut vertices,
                    x - m,
                    y - m,
                    x + w + m,
                    y + h + m,
                    tw,
                    th,
                    [*x, *y, *w, *h],
                    [2.0, *radius, *width, 0.0],
                    [0.0; 4],
                    [0.0; 4],
                    *color,
                    [0.0; 4],
                    clip_rect,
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
                let bx0 = clip_x.max(cx - radius) - 1.5;
                let by0 = clip_y.max(cy - radius) - 1.5;
                let bx1 = (clip_x + clip_w).min(cx + radius) + 1.5;
                let by1 = (clip_y + clip_h).min(cy + radius) + 1.5;
                push_quad(
                    &mut vertices,
                    bx0,
                    by0,
                    bx1,
                    by1,
                    tw,
                    th,
                    [*clip_x, *clip_y, *clip_w, *clip_h],
                    [3.0, *clip_radius, 0.0, 0.0],
                    [0.0; 4],
                    [*cx, *cy, *radius, 0.0],
                    *color,
                    [0.0; 4],
                    clip_rect,
                );
            }
            Command::Segment {
                ax,
                ay,
                bx,
                by,
                width,
                color,
            } => {
                let m = width * 0.5 + 1.5;
                let x0 = ax.min(*bx) - m;
                let y0 = ay.min(*by) - m;
                let x1 = ax.max(*bx) + m;
                let y1 = ay.max(*by) + m;
                push_quad(
                    &mut vertices,
                    x0,
                    y0,
                    x1,
                    y1,
                    tw,
                    th,
                    [0.0; 4],
                    [7.0, width * 0.5, 0.0, 0.0],
                    [*ax, *ay, *bx, *by],
                    [0.0; 4],
                    *color,
                    [0.0; 4],
                    clip_rect,
                );
            }
            Command::Glyph {
                x,
                y,
                w,
                h,
                color,
                ..
            } => {
                let Some(entry_idx) = command_entries[idx] else {
                    continue;
                };
                let p = placements[entry_idx];
                let uv = [
                    p.x as f32 / aw,
                    p.y as f32 / ah,
                    (p.x + p.w) as f32 / aw,
                    (p.y + p.h) as f32 / ah,
                ];
                push_quad(
                    &mut vertices,
                    *x as f32,
                    *y as f32,
                    (*x + *w as i32) as f32,
                    (*y + *h as i32) as f32,
                    tw,
                    th,
                    [*x as f32, *y as f32, *w as f32, *h as f32],
                    [4.0, 0.0, 0.0, 0.0],
                    [0.0; 4],
                    [0.0; 4],
                    *color,
                    uv,
                    clip_rect,
                );
            }
            Command::Pixmap {
                x,
                y,
                w,
                h,
                opacity,
                filter,
                ..
            } => {
                let Some(entry_idx) = command_entries[idx] else {
                    continue;
                };
                let p = placements[entry_idx];
                let uv = [
                    p.x as f32 / aw,
                    p.y as f32 / ah,
                    (p.x + p.w) as f32 / aw,
                    (p.y + p.h) as f32 / ah,
                ];
                let kind = match filter {
                    Filter::Nearest => 5.0,
                    Filter::Bilinear => 6.0,
                };
                let a = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
                push_quad(
                    &mut vertices,
                    *x,
                    *y,
                    x + w,
                    y + h,
                    tw,
                    th,
                    [*x, *y, *w, *h],
                    [kind, 0.0, 0.0, 0.0],
                    [0.0; 4],
                    [0.0; 4],
                    [255, 255, 255, a],
                    uv,
                    clip_rect,
                );
            }
        }
    }
    Ok(PreparedScene {
        vertices,
        atlas_w: width,
        atlas_h: height,
        atlas_data,
    })
}
