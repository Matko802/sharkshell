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
    pub clip_rr: [f32; 4],
}

#[derive(Clone, Copy)]
struct ClipState {
    rect: [f32; 4],
    rr: [f32; 4],
    radius: f32,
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
    entries: Vec<Entry>,
    command_entries: Vec<Option<usize>>,
    placements: Vec<Placement>,
    order: Vec<usize>,
}

impl Default for PreparedScene {
    fn default() -> Self {
        PreparedScene {
            vertices: Vec::new(),
            atlas_w: 1,
            atlas_h: 1,
            atlas_data: Vec::new(),
            entries: Vec::new(),
            command_entries: Vec::new(),
            placements: Vec::new(),
            order: Vec::new(),
        }
    }
}

impl PreparedScene {
    pub fn trim(&mut self) {
        self.vertices = Vec::new();
        self.atlas_w = 1;
        self.atlas_h = 1;
        self.atlas_data = Vec::new();
        self.entries = Vec::new();
        self.command_entries = Vec::new();
        self.placements = Vec::new();
        self.order = Vec::new();
    }

    pub fn prepare(
        &mut self,
        scene: &Scene,
        target: &Pixmap,
        max_tex: u32,
    ) -> Result<(), String> {
        let target_w = target.width();
        let target_h = target.height();
        if target_w == 0 || target_h == 0 {
            return Err("zero target".to_string());
        }
        self.entries.clear();
        self.command_entries.clear();
        self.command_entries.resize(scene.commands.len(), None);
        for (idx, command) in scene.commands.iter().enumerate() {
            let (w, h, kind, data) = match command {
                Command::Glyph { w, h, data, .. } => (*w, *h, EntryKind::Alpha, &data[..]),
                Command::Pixmap { pixmap, .. } => {
                    (pixmap.width(), pixmap.height(), EntryKind::Rgba, pixmap.data())
                }
                _ => continue,
            };
            if w == 0 || h == 0 {
                continue;
            }
            let required = if matches!(kind, EntryKind::Alpha) {
                (w as u64) * (h as u64)
            } else {
                (w as u64) * (h as u64) * 4
            };
            if (data.len() as u64) < required {
                continue;
            }
            let entry_idx = self.entries.len();
            self.entries.push(Entry {
                command: idx,
                w,
                h,
                kind,
            });
            self.command_entries[idx] = Some(entry_idx);
        }
        self.rebuild_atlas(scene, max_tex)?;
        let aw = self.atlas_w as f32;
        let ah = self.atlas_h as f32;
        let tw = target_w as f32;
        let th = target_h as f32;
        self.vertices.clear();
        let mut clips: Vec<ClipState> = Vec::new();
        for (idx, command) in scene.commands.iter().enumerate() {
            let clip = clips.last().copied();
            match command {
                Command::ClipPush {
                    x,
                    y,
                    w,
                    h,
                    round_x,
                    round_y,
                    round_w,
                    round_h,
                    round_radius,
                } => {
                    let mut rect = [*x, *y, *x + *w, *y + *h];
                    let parent = clips.last().copied();
                    if let Some(parent) = parent {
                        rect[0] = rect[0].max(parent.rect[0]);
                        rect[1] = rect[1].max(parent.rect[1]);
                        rect[2] = rect[2].min(parent.rect[2]);
                        rect[3] = rect[3].min(parent.rect[3]);
                    }
                    let mut rr = [0.0; 4];
                    let mut radius = 0.0;
                    if *round_radius > 0.0 && *round_w > 0.0 && *round_h > 0.0 {
                        rr = [*round_x, *round_y, *round_w, *round_h];
                        radius = *round_radius;
                    } else if let Some(parent) = parent {
                        if parent.radius > 0.0 {
                            rr = parent.rr;
                            radius = parent.radius;
                        }
                    }
                    clips.push(ClipState { rect, rr, radius });
                }
                Command::ClipPop => {
                    clips.pop();
                }
                Command::Rect { x, y, w, h, color } => {
                    push_quad(
                        &mut self.vertices,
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
                        clip,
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
                        &mut self.vertices,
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
                        clip,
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
                        &mut self.vertices,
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
                        clip,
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
                        &mut self.vertices,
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
                        clip,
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
                    let m = width * 0.5 + 1.5;
                    let x0 = ax.min(*bx) - m;
                    let y0 = ay.min(*by) - m;
                    let x1 = ax.max(*bx) + m;
                    let y1 = ay.max(*by) + m;
                    push_quad(
                        &mut self.vertices,
                        x0,
                        y0,
                        x1,
                        y1,
                        tw,
                        th,
                        [0.0; 4],
                        [7.0, width * 0.5, if *round_cap { 1.0 } else { 0.0 }, 0.0],
                        [*ax, *ay, *bx, *by],
                        [0.0; 4],
                        *color,
                        [0.0; 4],
                        clip,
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
                    let Some(entry_idx) = self.command_entries[idx] else {
                        continue;
                    };
                    let p = self.placements[entry_idx];
                    let uv = [
                        p.x as f32 / aw,
                        p.y as f32 / ah,
                        (p.x + p.w) as f32 / aw,
                        (p.y + p.h) as f32 / ah,
                    ];
                    push_quad(
                        &mut self.vertices,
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
                        clip,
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
                    let Some(entry_idx) = self.command_entries[idx] else {
                        continue;
                    };
                    let p = self.placements[entry_idx];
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
                        &mut self.vertices,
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
                        clip,
                    );
                }
            }
        }
        Ok(())
    }

    fn rebuild_atlas(&mut self, scene: &Scene, max_tex: u32) -> Result<(), String> {
        if self.entries.is_empty() {
            self.atlas_w = 1;
            self.atlas_h = 1;
            self.atlas_data.clear();
            self.atlas_data.resize(4, 0);
            self.placements.clear();
            return Ok(());
        }
        let mut width = 256u32;
        for entry in &self.entries {
            width = width.max(entry.w.saturating_add(2));
        }
        if width > max_tex {
            return Err(format!("atlas width {} exceeds {}", width, max_tex));
        }
        self.order.clear();
        self.order.extend(0..self.entries.len());
        {
            let entries = &self.entries;
            self.order.sort_by_key(|&idx| Reverse(entries[idx].h));
        }
        self.placements.clear();
        self.placements.resize(self.entries.len(), Placement::default());
        let mut x = 1u32;
        let mut y = 1u32;
        let mut row_h = 0u32;
        for order_idx in 0..self.order.len() {
            let idx = self.order[order_idx];
            let entry = self.entries[idx];
            if x + entry.w + 1 > width {
                x = 1;
                y = y.saturating_add(row_h).saturating_add(2);
                row_h = 0;
            }
            if x + entry.w + 1 > width {
                return Err("atlas entry too wide".to_string());
            }
            self.placements[idx] = Placement {
                x,
                y,
                w: entry.w,
                h: entry.h,
            };
            x += entry.w + 2;
            row_h = row_h.max(entry.h);
        }
        let height = y.saturating_add(row_h).saturating_add(2);
        if height > max_tex {
            return Err(format!("atlas height {} exceeds {}", height, max_tex));
        }
        let atlas_pixels = width as u64 * height as u64;
        if atlas_pixels > 64_000_000 {
            return Err("atlas too large".to_string());
        }
        let atlas_len = atlas_pixels as usize * 4;
        if self.atlas_data.capacity() > atlas_len.saturating_mul(2).saturating_add(65_536) {
            self.atlas_data = Vec::new();
        }
        self.atlas_data.clear();
        self.atlas_data.resize(atlas_len, 0);
        for idx in 0..self.entries.len() {
            let entry = self.entries[idx];
            let p = self.placements[idx];
            let data = match &scene.commands[entry.command] {
                Command::Glyph { data, .. } => &data[..],
                Command::Pixmap { pixmap, .. } => pixmap.data(),
                _ => continue,
            };
            match entry.kind {
                EntryKind::Rgba => blit_rgba(&mut self.atlas_data, width, p, data),
                EntryKind::Alpha => blit_alpha(&mut self.atlas_data, width, p, data),
            }
        }
        self.atlas_w = width;
        self.atlas_h = height;
        Ok(())
    }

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

#[derive(Clone, Copy)]
struct Entry {
    command: usize,
    w: u32,
    h: u32,
    kind: EntryKind,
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
    clip_state: Option<ClipState>,
) {
    if let Some(state) = clip_state {
        let c = state.rect;
        x0 = x0.max(c[0]);
        y0 = y0.max(c[1]);
        x1 = x1.min(c[2]);
        y1 = y1.min(c[3]);
    }
    if !(x1 > x0 && y1 > y0) || target_w <= 0.0 || target_h <= 0.0 {
        return;
    }
    let (clip_rr, clip_radius) = match clip_state {
        Some(state) if state.radius > 0.0 && state.rr[2] > 0.0 && state.rr[3] > 0.0 => {
            (state.rr, state.radius)
        }
        _ => ([0.0; 4], 0.0),
    };
    let mut params = params;
    params[3] = clip_radius;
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
            clip_rr,
        });
    }
}

