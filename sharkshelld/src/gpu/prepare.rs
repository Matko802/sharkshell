use std::cmp::Reverse;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use tiny_skia::Pixmap;

use super::scene::{Command, Filter, Scene, TextureKey};

static NEXT_ATLAS_GENERATION: AtomicU64 = AtomicU64::new(1);

fn next_atlas_generation() -> u64 {
    NEXT_ATLAS_GENERATION.fetch_add(1, Ordering::Relaxed)
}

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
    pub extra: [f32; 4],
    pub uv2: [f32; 4],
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

#[derive(Clone)]
enum EntrySource {
    Glyph(Rc<[u8]>),
    Pixmap(Rc<Pixmap>),
}

impl PartialEq for EntrySource {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (EntrySource::Glyph(a), EntrySource::Glyph(b)) => Rc::ptr_eq(a, b),
            (EntrySource::Pixmap(a), EntrySource::Pixmap(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl Eq for EntrySource {}

#[derive(Clone)]
struct AtlasKey {
    source: EntrySource,
    w: u32,
    h: u32,
    kind: EntryKind,
}

impl PartialEq for AtlasKey {
    fn eq(&self, other: &Self) -> bool {
        self.w == other.w
            && self.h == other.h
            && self.kind == other.kind
            && self.source == other.source
    }
}

impl Eq for AtlasKey {}

#[derive(Clone)]
pub struct TextureSource {
    pub key: TextureKey,
    pub pixmap: Rc<Pixmap>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawTexture {
    Atlas,
    Texture(TextureKey),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawRange {
    pub texture: DrawTexture,
    pub first: u32,
    pub count: u32,
}

pub struct PreparedScene {
    pub vertices: Vec<Vertex>,
    pub atlas_w: u32,
    pub atlas_h: u32,
    pub atlas_data: Vec<u8>,
    pub atlas_generation: u64,
    pub draws: Vec<DrawRange>,
    pub textures: Vec<TextureSource>,
    entries: Vec<Entry>,
    command_entries: Vec<Option<usize>>,
    previous_entries: Vec<Option<usize>>,
    placements: Vec<Placement>,
    order: Vec<usize>,
    atlas_keys: Vec<AtlasKey>,
    keys: Vec<AtlasKey>,
    clips: Vec<ClipState>,
}

impl Default for PreparedScene {
    fn default() -> Self {
        PreparedScene {
            vertices: Vec::new(),
            atlas_w: 1,
            atlas_h: 1,
            atlas_data: Vec::new(),
            atlas_generation: 0,
            draws: Vec::new(),
            textures: Vec::new(),
            entries: Vec::new(),
            command_entries: Vec::new(),
            previous_entries: Vec::new(),
            placements: Vec::new(),
            order: Vec::new(),
            atlas_keys: Vec::new(),
            keys: Vec::new(),
            clips: Vec::new(),
        }
    }
}

impl PreparedScene {
    pub fn prepare(
        &mut self,
        scene: &Scene,
        target: &Pixmap,
        max_tex: u32,
        max_retained: usize,
    ) -> Result<(), String> {
        self.prepare_size(scene, target.width(), target.height(), max_tex, max_retained)
    }

    pub fn prepare_size(
        &mut self,
        scene: &Scene,
        target_w: u32,
        target_h: u32,
        max_tex: u32,
        max_retained: usize,
    ) -> Result<(), String> {
        if target_w == 0 || target_h == 0 {
            return Err("zero target".to_string());
        }
        self.entries.clear();
        self.draws.clear();
        self.textures.clear();
        self.command_entries.clear();
        self.command_entries.resize(scene.commands.len(), None);
        self.previous_entries.clear();
        self.previous_entries.resize(scene.commands.len(), None);
        self.keys.clear();
        for (idx, command) in scene.commands.iter().enumerate() {
            match command {
                Command::Glyph { w, h, data, .. } => {
                    let (w, h) = (*w, *h);
                    if w == 0 || h == 0 || data.len() < (w as u64 * h as u64) as usize {
                        continue;
                    }
                    let entry_idx = self.entries.len();
                    self.entries.push(Entry {
                        command: idx,
                        which: 0,
                        w,
                        h,
                        kind: EntryKind::Alpha,
                    });
                    self.keys.push(AtlasKey {
                        source: EntrySource::Glyph(Rc::clone(data)),
                        w,
                        h,
                        kind: EntryKind::Alpha,
                    });
                    self.command_entries[idx] = Some(entry_idx);
                }
                Command::Pixmap { pixmap, .. } => {
                    let (w, h) = (pixmap.width(), pixmap.height());
                    if w == 0
                        || h == 0
                        || pixmap.data().len() < (w as u64 * h as u64 * 4) as usize
                    {
                        continue;
                    }
                    let entry_idx = self.entries.len();
                    self.entries.push(Entry {
                        command: idx,
                        which: 0,
                        w,
                        h,
                        kind: EntryKind::Rgba,
                    });
                    self.keys.push(AtlasKey {
                        source: EntrySource::Pixmap(Rc::clone(pixmap)),
                        w,
                        h,
                        kind: EntryKind::Rgba,
                    });
                    self.command_entries[idx] = Some(entry_idx);
                }
                Command::Texture {
                    pixmap, key, ..
                } => {
                    let (w, h) = (pixmap.width(), pixmap.height());
                    if w == 0
                        || h == 0
                        || pixmap.data().len() < (w as u64 * h as u64 * 4) as usize
                    {
                        continue;
                    }
                    if self.textures.iter().any(|source| source.key == *key) {
                        continue;
                    }
                    if self.textures.len() < max_retained {
                        self.textures.push(TextureSource {
                            key: *key,
                            pixmap: Rc::clone(pixmap),
                        });
                    } else {
                        let entry_idx = self.entries.len();
                        self.entries.push(Entry {
                            command: idx,
                            which: 0,
                            w,
                            h,
                            kind: EntryKind::Rgba,
                        });
                        self.keys.push(AtlasKey {
                            source: EntrySource::Pixmap(Rc::clone(pixmap)),
                            w,
                            h,
                            kind: EntryKind::Rgba,
                        });
                        self.command_entries[idx] = Some(entry_idx);
                    }
                }
                Command::Liquid {
                    active, previous, ..
                } => {
                    let aw = active.width();
                    let ah = active.height();
                    if aw > 0
                        && ah > 0
                        && active.data().len() >= (aw as u64 * ah as u64 * 4) as usize
                    {
                        let entry_idx = self.entries.len();
                        self.entries.push(Entry {
                            command: idx,
                            which: 0,
                            w: aw,
                            h: ah,
                            kind: EntryKind::Rgba,
                        });
                        self.keys.push(AtlasKey {
                            source: EntrySource::Pixmap(Rc::clone(active)),
                            w: aw,
                            h: ah,
                            kind: EntryKind::Rgba,
                        });
                        self.command_entries[idx] = Some(entry_idx);
                    }
                    let pw = previous.width();
                    let ph = previous.height();
                    if pw > 0
                        && ph > 0
                        && previous.data().len() >= (pw as u64 * ph as u64 * 4) as usize
                    {
                        let entry_idx = self.entries.len();
                        self.entries.push(Entry {
                            command: idx,
                            which: 1,
                            w: pw,
                            h: ph,
                            kind: EntryKind::Rgba,
                        });
                        self.keys.push(AtlasKey {
                            source: EntrySource::Pixmap(Rc::clone(previous)),
                            w: pw,
                            h: ph,
                            kind: EntryKind::Rgba,
                        });
                        self.previous_entries[idx] = Some(entry_idx);
                    }
                }
                _ => {}
            }
        }
        self.rebuild_atlas(scene, max_tex)?;
        let aw = self.atlas_w as f32;
        let ah = self.atlas_h as f32;
        let tw = target_w as f32;
        let th = target_h as f32;
        self.vertices.clear();
        self.clips.clear();
        for (idx, command) in scene.commands.iter().enumerate() {
            let clip = self.clips.last().copied();
            let before = self.vertices.len();
            let texture = match command {
                Command::Texture { key, .. } => {
                    if self.command_entries[idx].is_some() {
                        DrawTexture::Atlas
                    } else {
                        DrawTexture::Texture(*key)
                    }
                }
                _ => DrawTexture::Atlas,
            };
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
                    let parent = self.clips.last().copied();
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
                    self.clips.push(ClipState { rect, rr, radius });
                }
                Command::ClipPop => {
                    self.clips.pop();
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
                Command::Liquid {
                    viewport,
                    ratios,
                    cosines,
                    sines,
                    crossfade,
                    background,
                    light,
                    ..
                } => {
                    let (Some(active_entry), Some(previous_entry)) =
                        (self.command_entries[idx], self.previous_entries[idx])
                    else {
                        continue;
                    };
                    let ap = self.placements[active_entry];
                    let pp = self.placements[previous_entry];
                    let active_uv = [
                        (ap.x as f32 + 0.5) / aw,
                        (ap.y as f32 + 0.5) / ah,
                        ((ap.x + ap.w) as f32 - 0.5) / aw,
                        ((ap.y + ap.h) as f32 - 0.5) / ah,
                    ];
                    let previous_uv = [
                        (pp.x as f32 + 0.5) / aw,
                        (pp.y as f32 + 0.5) / ah,
                        ((pp.x + pp.w) as f32 - 0.5) / aw,
                        ((pp.y + pp.h) as f32 - 0.5) / ah,
                    ];
                    push_quad_inner(
                        &mut self.vertices,
                        0.0,
                        0.0,
                        tw,
                        th,
                        tw,
                        th,
                        [viewport[0], viewport[1], tw, th],
                        [8.0, *crossfade, if *light { 1.0 } else { 0.0 }, 0.0],
                        [ratios[0], ratios[1], 0.0, 0.0],
                        [cosines[0], cosines[1], cosines[2], 0.0],
                        *background,
                        active_uv,
                        [sines[0], sines[1], sines[2], 0.0],
                        previous_uv,
                        clip,
                    );
                }
                Command::Texture {
                    x,
                    y,
                    w,
                    h,
                    opacity,
                    filter,
                    ..
                } => {
                    let uv = if let Some(entry_idx) = self.command_entries[idx] {
                        let p = self.placements[entry_idx];
                        [
                            p.x as f32 / aw,
                            p.y as f32 / ah,
                            (p.x + p.w) as f32 / aw,
                            (p.y + p.h) as f32 / ah,
                        ]
                    } else {
                        [0.0, 0.0, 1.0, 1.0]
                    };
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
            if self.vertices.len() > before {
                let first = before as u32;
                let count = (self.vertices.len() - before) as u32;
                if let Some(last) = self.draws.last_mut() {
                    if last.texture == texture && last.first + last.count == first {
                        last.count += count;
                    } else {
                        self.draws.push(DrawRange {
                            texture,
                            first,
                            count,
                        });
                    }
                } else {
                    self.draws.push(DrawRange {
                        texture,
                        first,
                        count,
                    });
                }
            }
        }
        Ok(())
    }

    fn rebuild_atlas(
        &mut self,
        scene: &Scene,
        max_tex: u32,
    ) -> Result<(), String> {
        if self.keys == self.atlas_keys && !self.atlas_data.is_empty() {
            return Ok(());
        }
        if self.entries.is_empty() {
            self.atlas_w = 1;
            self.atlas_h = 1;
            self.atlas_data.clear();
            self.atlas_data.resize(4, 0);
            self.placements.clear();
            std::mem::swap(&mut self.atlas_keys, &mut self.keys);
            self.atlas_generation = next_atlas_generation();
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
            let data = match (&scene.commands[entry.command], entry.which) {
                (Command::Glyph { data, .. }, _) => &data[..],
                (Command::Pixmap { pixmap, .. }, _) => pixmap.data(),
                (Command::Texture { pixmap, .. }, _) => pixmap.data(),
                (Command::Liquid { active, .. }, 0) => active.data(),
                (Command::Liquid { previous, .. }, _) => previous.data(),
                _ => continue,
            };
            match entry.kind {
                EntryKind::Rgba => blit_rgba(&mut self.atlas_data, width, p, data),
                EntryKind::Alpha => blit_alpha(&mut self.atlas_data, width, p, data),
            }
        }
        self.atlas_w = width;
        self.atlas_h = height;
        std::mem::swap(&mut self.atlas_keys, &mut self.keys);
        self.atlas_generation = next_atlas_generation();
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum EntryKind {
    Rgba,
    Alpha,
}

#[derive(Clone, Copy)]
struct Entry {
    command: usize,
    which: u8,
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
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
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
    push_quad_inner(
        vertices,
        x0,
        y0,
        x1,
        y1,
        target_w,
        target_h,
        rect,
        params,
        clip,
        circle,
        color,
        uv,
        [0.0; 4],
        [0.0; 4],
        clip_state,
    );
}

fn push_quad_inner(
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
    extra: [f32; 4],
    uv2: [f32; 4],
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
            extra,
            uv2,
        });
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use tiny_skia::{IntSize, Pixmap};

    use super::*;

    fn solid(w: u32, h: u32, rgba: [u8; 4]) -> Rc<Pixmap> {
        let mut data = vec![0u8; (w * h * 4) as usize];
        for px in data.chunks_exact_mut(4) {
            px.copy_from_slice(&rgba);
        }
        let size = IntSize::from_wh(w, h).unwrap();
        Rc::new(Pixmap::from_vec(data, size).unwrap())
    }

    #[test]
    fn vertex_layout_matches_shader_attributes() {
        assert_eq!(std::mem::size_of::<Vertex>(), 160);
        assert_eq!(std::mem::offset_of!(Vertex, pos), 0);
        assert_eq!(std::mem::offset_of!(Vertex, pix), 8);
        assert_eq!(std::mem::offset_of!(Vertex, rect), 16);
        assert_eq!(std::mem::offset_of!(Vertex, params), 32);
        assert_eq!(std::mem::offset_of!(Vertex, clip), 48);
        assert_eq!(std::mem::offset_of!(Vertex, circle), 64);
        assert_eq!(std::mem::offset_of!(Vertex, color), 80);
        assert_eq!(std::mem::offset_of!(Vertex, uv), 96);
        assert_eq!(std::mem::offset_of!(Vertex, clip_rr), 112);
        assert_eq!(std::mem::offset_of!(Vertex, extra), 128);
        assert_eq!(std::mem::offset_of!(Vertex, uv2), 144);
    }

    #[test]
    fn liquid_prepare_emits_active_previous_and_uniforms() {
        let active = solid(2, 2, [255, 0, 0, 255]);
        let previous = solid(2, 2, [0, 0, 255, 255]);
        let target = Pixmap::new(64, 32).unwrap();
        let scene = Scene {
            commands: vec![
                Command::ClipPush {
                    x: 0.0,
                    y: 0.0,
                    w: 64.0,
                    h: 32.0,
                    round_x: 0.0,
                    round_y: 0.0,
                    round_w: 64.0,
                    round_h: 32.0,
                    round_radius: 8.0,
                },
                Command::Liquid {
                    active: Rc::clone(&active),
                    previous: Rc::clone(&previous),
                    viewport: [64.0, 32.0],
                    ratios: [1.5, 0.5],
                    cosines: [0.1, 0.2, 0.3],
                    sines: [0.4, 0.5, 0.6],
                    crossfade: 0.25,
                    background: [10, 20, 30, 255],
                    light: true,
                },
                Command::ClipPop,
            ],
        };
        let mut prepared = PreparedScene::default();
        prepared.prepare(&scene, &target, 4096, 48).unwrap();
        assert_eq!(prepared.placements.len(), 2);
        assert_eq!(prepared.vertices.len(), 6);
        let active_placement = prepared.placements[0];
        let previous_placement = prepared.placements[1];
        assert_eq!(
            get_rgba(
                &prepared.atlas_data,
                prepared.atlas_w,
                active_placement.x,
                active_placement.y,
            ),
            [255, 0, 0, 255]
        );
        assert_eq!(
            get_rgba(
                &prepared.atlas_data,
                prepared.atlas_w,
                previous_placement.x,
                previous_placement.y,
            ),
            [0, 0, 255, 255]
        );
        let aw = prepared.atlas_w as f32;
        let ah = prepared.atlas_h as f32;
        let active_uv = [
            (active_placement.x as f32 + 0.5) / aw,
            (active_placement.y as f32 + 0.5) / ah,
            ((active_placement.x + active_placement.w) as f32 - 0.5) / aw,
            ((active_placement.y + active_placement.h) as f32 - 0.5) / ah,
        ];
        let previous_uv = [
            (previous_placement.x as f32 + 0.5) / aw,
            (previous_placement.y as f32 + 0.5) / ah,
            ((previous_placement.x + previous_placement.w) as f32 - 0.5) / aw,
            ((previous_placement.y + previous_placement.h) as f32 - 0.5) / ah,
        ];
        for vertex in &prepared.vertices {
            assert_eq!(vertex.rect, [64.0, 32.0, 64.0, 32.0]);
            assert_eq!(vertex.params, [8.0, 0.25, 1.0, 8.0]);
            assert_eq!(vertex.clip, [1.5, 0.5, 0.0, 0.0]);
            assert_eq!(vertex.circle, [0.1, 0.2, 0.3, 0.0]);
            assert_eq!(vertex.extra, [0.4, 0.5, 0.6, 0.0]);
            assert_eq!(vertex.color, [10.0 / 255.0, 20.0 / 255.0, 30.0 / 255.0, 1.0]);
            assert_eq!(vertex.clip_rr, [0.0, 0.0, 64.0, 32.0]);
            for (a, b) in vertex.uv.iter().zip(active_uv.iter()) {
                assert!((a - b).abs() < 1e-6);
            }
            for (a, b) in vertex.uv2.iter().zip(previous_uv.iter()) {
                assert!((a - b).abs() < 1e-6);
            }
        }
        assert_eq!(prepared.vertices[0].pix, [0.0, 0.0]);
        assert_eq!(prepared.vertices[1].pix, [64.0, 0.0]);
        assert_eq!(prepared.vertices[2].pix, [64.0, 32.0]);
        assert_eq!(prepared.vertices[5].pix, [0.0, 32.0]);
        assert_eq!(prepared.vertices[0].pos, [-1.0, -1.0]);
        assert_eq!(prepared.vertices[2].pos, [1.0, 1.0]);
    }

    #[test]
    fn liquid_prepare_keeps_distinct_entries_for_shared_pixmap() {
        let shared = solid(4, 4, [7, 8, 9, 255]);
        let target = Pixmap::new(16, 16).unwrap();
        let scene = Scene {
            commands: vec![Command::Liquid {
                active: Rc::clone(&shared),
                previous: Rc::clone(&shared),
                viewport: [16.0, 16.0],
                ratios: [1.0, 1.0],
                cosines: [1.0, 1.0, 1.0],
                sines: [0.0, 0.0, 0.0],
                crossfade: 1.0,
                background: [0, 0, 0, 255],
                light: false,
            }],
        };
        let mut prepared = PreparedScene::default();
        prepared.prepare(&scene, &target, 4096, 48).unwrap();
        assert_eq!(prepared.placements.len(), 2);
        assert_eq!(prepared.vertices.len(), 6);
        assert_ne!(prepared.vertices[0].uv, prepared.vertices[0].uv2);
        assert_eq!(prepared.vertices[0].params[0], 8.0);
        assert_eq!(prepared.vertices[0].params[2], 0.0);
    }

    #[test]
    fn atlas_generation_reuses_unchanged_sources() {
        let active = solid(4, 4, [10, 20, 30, 255]);
        let previous = solid(4, 4, [40, 50, 60, 255]);
        let target = Pixmap::new(32, 32).unwrap();
        let scene = Scene {
            commands: vec![Command::Liquid {
                active: Rc::clone(&active),
                previous: Rc::clone(&previous),
                viewport: [32.0, 32.0],
                ratios: [1.0, 1.0],
                cosines: [1.0, 1.0, 1.0],
                sines: [0.0, 0.0, 0.0],
                crossfade: 1.0,
                background: [0, 0, 0, 255],
                light: false,
            }],
        };
        let mut prepared = PreparedScene::default();
        prepared.prepare(&scene, &target, 4096, 48).unwrap();
        let generation = prepared.atlas_generation;
        let atlas = prepared.atlas_data.clone();
        prepared.prepare(&scene, &target, 4096, 48).unwrap();
        assert_eq!(prepared.atlas_generation, generation);
        assert_eq!(prepared.atlas_data, atlas);
        let next = solid(4, 4, [70, 80, 90, 255]);
        let changed = Scene {
            commands: vec![Command::Liquid {
                active: Rc::clone(&next),
                previous: Rc::clone(&previous),
                viewport: [32.0, 32.0],
                ratios: [1.0, 1.0],
                cosines: [1.0, 1.0, 1.0],
                sines: [0.0, 0.0, 0.0],
                crossfade: 1.0,
                background: [0, 0, 0, 255],
                light: false,
            }],
        };
        prepared.prepare(&changed, &target, 4096, 48).unwrap();
        assert_ne!(prepared.atlas_generation, generation);
    }

    #[test]
    fn retained_texture_uses_texture_range_and_no_atlas_entry() {
        let pix = solid(8, 8, [10, 20, 30, 255]);
        let target = Pixmap::new(32, 32).unwrap();
        let key = TextureKey { id: 7, revision: 1 };
        let scene = Scene {
            commands: vec![Command::Texture {
                x: 4.0,
                y: 6.0,
                w: 8.0,
                h: 8.0,
                pixmap: Rc::clone(&pix),
                key,
                opacity: 0.5,
                filter: Filter::Nearest,
            }],
        };
        let mut prepared = PreparedScene::default();
        prepared.prepare(&scene, &target, 4096, 48).unwrap();
        assert_eq!(prepared.textures.len(), 1);
        assert_eq!(prepared.textures[0].key, key);
        assert_eq!(prepared.draws.len(), 1);
        assert_eq!(prepared.draws[0].texture, DrawTexture::Texture(key));
        assert_eq!(prepared.draws[0].count, 6);
        assert_eq!(prepared.entries.len(), 0);
        assert_eq!(prepared.vertices[0].params[0], 5.0);
        assert_eq!(prepared.vertices[0].uv, [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn texture_overflow_falls_back_to_atlas_range() {
        let pix = solid(8, 8, [40, 50, 60, 255]);
        let target = Pixmap::new(32, 32).unwrap();
        let scene = Scene {
            commands: vec![Command::Texture {
                x: 0.0,
                y: 0.0,
                w: 8.0,
                h: 8.0,
                pixmap: Rc::clone(&pix),
                key: TextureKey { id: 9, revision: 1 },
                opacity: 1.0,
                filter: Filter::Nearest,
            }],
        };
        let mut prepared = PreparedScene::default();
        prepared.prepare(&scene, &target, 4096, 0).unwrap();
        assert!(prepared.textures.is_empty());
        assert_eq!(prepared.entries.len(), 1);
        assert_eq!(prepared.draws.len(), 1);
        assert_eq!(prepared.draws[0].texture, DrawTexture::Atlas);
        let vertex = prepared.vertices[0];
        let p = prepared.placements[0];
        let aw = prepared.atlas_w as f32;
        let ah = prepared.atlas_h as f32;
        assert_eq!(vertex.uv[0], p.x as f32 / aw);
        assert_eq!(vertex.uv[1], p.y as f32 / ah);
        assert_eq!(vertex.uv[2], (p.x + p.w) as f32 / aw);
        assert_eq!(vertex.uv[3], (p.y + p.h) as f32 / ah);
        assert_eq!(
            get_rgba(&prepared.atlas_data, prepared.atlas_w, p.x, p.y),
            [40, 50, 60, 255]
        );
    }
}
