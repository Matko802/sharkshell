use std::fs::{self, File};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use image::codecs::gif::GifDecoder;
use image::codecs::webp::WebPDecoder;
use image::imageops::FilterType;
use image::{AnimationDecoder, RgbaImage};
use sha2::{Digest, Sha256};
use tiny_skia::{
    BlendMode, FilterQuality, IntSize, Pixmap, PixmapMut, PixmapPaint, Transform,
};

use crate::gpu::{self, Command as GpuCommand, Filter as GpuFilter};

pub(crate) const MAX_WIDTH: u32 = 1920;
pub(crate) const MAX_HEIGHT: u32 = 1080;
pub(crate) const MAX_VIDEO_FPS: u32 = 30;
const CACHE_MAGIC: &[u8; 8] = b"SHKWALL1";
const CACHE_VERSION: &str = "v1";
static CACHE_WRITE_SEQ: AtomicU64 = AtomicU64::new(0);

pub(crate) enum LoadedMedia {
    Static {
        pixmap: Pixmap,
        overview: Option<(Pixmap, Pixmap)>,
        cache_path: Option<PathBuf>,
        source_path: String,
    },
    Animated {
        frames: Vec<Pixmap>,
        delays: Vec<Duration>,
    },
    Video {
        width: u32,
        height: u32,
    },
}

pub(crate) struct StaticSource {
    pub source: Option<Rc<Pixmap>>,
    pub cache_path: Option<PathBuf>,
    pub source_path: String,
}

pub(crate) struct StaticOverview {
    pub dark: Rc<Pixmap>,
    pub light: Rc<Pixmap>,
}

pub(crate) enum MediaKind {
    Static(StaticSource),
    Animated {
        frames: Vec<Rc<Pixmap>>,
        delays: Vec<Duration>,
        index: usize,
        next_at: Instant,
    },
    Video {
        frame: Option<Rc<Pixmap>>,
    },
}

pub(crate) struct Media {
    pub kind: MediaKind,
    pub overview: Option<StaticOverview>,
}

impl Media {
    pub(crate) fn still(pixmap: Rc<Pixmap>) -> Self {
        Media {
            kind: MediaKind::Static(StaticSource {
                source: Some(pixmap),
                cache_path: None,
                source_path: String::new(),
            }),
            overview: None,
        }
    }

    pub(crate) fn current_source(&self) -> Option<&Rc<Pixmap>> {
        current_source(self)
    }

    pub(crate) fn advance_animation(&mut self, now: Instant) -> bool {
        let MediaKind::Animated {
            frames,
            delays,
            index,
            next_at,
        } = &mut self.kind
        else {
            return false;
        };
        if frames.is_empty() || now < *next_at {
            return false;
        }
        *index = (*index + 1) % frames.len();
        *next_at = now + frame_delay(delays, *index);
        true
    }

    pub(crate) fn next_frame_at(&self) -> Option<Instant> {
        match &self.kind {
            MediaKind::Animated { next_at, .. } => Some(*next_at),
            _ => None,
        }
    }

    pub(crate) fn ensure_static_source(&mut self) {
        let MediaKind::Static(state) = &mut self.kind else {
            return;
        };
        if state.source.is_some() {
            return;
        }
        let loaded = state
            .cache_path
            .as_deref()
            .and_then(read_cached_pixmap)
            .or_else(|| reload_static_pixmap(&state.source_path));
        if let Some(pixmap) = loaded {
            state.source = Some(Rc::new(pixmap));
        }
    }

    pub(crate) fn release_static_source(&mut self) {
        let MediaKind::Static(state) = &mut self.kind else {
            return;
        };
        state.source = None;
    }
}

pub(crate) enum VideoEvent {
    Frame(u64, u32, u32, Vec<u8>),
    Exit(u64),
}

pub(crate) fn frame_delay(delays: &[Duration], index: usize) -> Duration {
    delays
        .get(index)
        .copied()
        .unwrap_or(Duration::from_millis(100))
        .max(Duration::from_millis(10))
}

pub(crate) fn current_source(media: &Media) -> Option<&Rc<Pixmap>> {
    match &media.kind {
        MediaKind::Static(state) => state.source.as_ref(),
        MediaKind::Animated { frames, index, .. } => frames.get(*index),
        MediaKind::Video { frame, .. } => frame.as_ref(),
    }
}

pub(crate) fn cover_geometry(
    target_w: f32,
    target_h: f32,
    src_w: f32,
    src_h: f32,
    pos_x: f32,
    pos_y: f32,
) -> (f32, f32, f32, f32) {
    let cover = (target_w / src_w).max(target_h / src_h);
    let draw_w = src_w * cover;
    let draw_h = src_h * cover;
    let dx = (target_w - draw_w) * pos_x.clamp(0.0, 1.0);
    let dy = (target_h - draw_h) * pos_y.clamp(0.0, 1.0);
    (dx, dy, draw_w, draw_h)
}

pub(crate) fn draw_media(
    pixmap: &mut PixmapMut,
    media: &Media,
    pos_x: f32,
    pos_y: f32,
    opacity: f32,
) {
    let Some(source) = current_source(media) else {
        return;
    };
    draw_pixmap_cover(pixmap, source, pos_x, pos_y, opacity);
}

pub(crate) fn draw_pixmap_cover(
    pixmap: &mut PixmapMut,
    source: &Pixmap,
    pos_x: f32,
    pos_y: f32,
    opacity: f32,
) {
    if source.width() == 0 || source.height() == 0 || opacity <= 0.0 {
        return;
    }
    let pw = pixmap.width() as f32;
    let ph = pixmap.height() as f32;
    let (dx, dy, draw_w, _) =
        cover_geometry(pw, ph, source.width() as f32, source.height() as f32, pos_x, pos_y);
    let cover = draw_w / source.width() as f32;
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        opacity: opacity.clamp(0.0, 1.0),
        blend_mode: BlendMode::SourceOver,
    };
    let transform = Transform::from_row(cover, 0.0, 0.0, cover, dx, dy);
    pixmap.draw_pixmap(0, 0, source.as_ref(), &paint, transform, None);
}

pub(crate) fn push_media_scene(
    scene: &mut gpu::Scene,
    target_w: f32,
    target_h: f32,
    media: &Media,
    pos_x: f32,
    pos_y: f32,
    opacity: f32,
) {
    let Some(source) = current_source(media) else {
        return;
    };
    push_pixmap_scene(scene, target_w, target_h, source, pos_x, pos_y, opacity);
}

pub(crate) fn push_pixmap_scene(
    scene: &mut gpu::Scene,
    target_w: f32,
    target_h: f32,
    source: &Rc<Pixmap>,
    pos_x: f32,
    pos_y: f32,
    opacity: f32,
) {
    let src_w = source.width();
    let src_h = source.height();
    if src_w == 0 || src_h == 0 || opacity <= 0.0 {
        return;
    }
    let (dx, dy, draw_w, draw_h) = cover_geometry(
        target_w,
        target_h,
        src_w as f32,
        src_h as f32,
        pos_x,
        pos_y,
    );
    scene.commands.push(GpuCommand::Pixmap {
        x: dx,
        y: dy,
        w: draw_w,
        h: draw_h,
        pixmap: Rc::clone(source),
        opacity: opacity.clamp(0.0, 1.0),
        filter: GpuFilter::Bilinear,
    });
}

fn blur_image(source: &Pixmap, max_dim: u32, sigma: f32) -> RgbaImage {
    let width = source.width();
    let height = source.height();
    if width == 0 || height == 0 {
        return RgbaImage::new(1, 1);
    }
    let max_dim = max_dim.max(1);
    let current = width.max(height);
    let (target_w, target_h) = if current > max_dim {
        let scale = max_dim as f32 / current as f32;
        (
            ((width as f32 * scale).round() as u32).max(1),
            ((height as f32 * scale).round() as u32).max(1),
        )
    } else {
        (width, height)
    };
    let tw = target_w as usize;
    let th = target_h as usize;
    let sw = width as usize;
    let sh = height as usize;
    let src = source.data();
    let mut raw = vec![0u8; tw * th * 4];
    for y in 0..th {
        let sy0 = y * sh / th;
        let sy1 = (((y + 1) * sh) / th).max(sy0 + 1).min(sh);
        let sy_span = sy1 - sy0;
        let dst_row = &mut raw[y * tw * 4..(y + 1) * tw * 4];
        for x in 0..tw {
            let sx0 = x * sw / tw;
            let sx1 = (((x + 1) * sw) / tw).max(sx0 + 1).min(sw);
            let sx_span = sx1 - sx0;
            let mut acc = [0u32; 4];
            for j in 0..4usize {
                let sy = (sy0 + ((2 * j + 1) * sy_span) / 8).min(sy1 - 1);
                let row = &src[sy * sw * 4..(sy + 1) * sw * 4];
                for i in 0..4usize {
                    let sx = (sx0 + ((2 * i + 1) * sx_span) / 8).min(sx1 - 1);
                    let p = &row[sx * 4..sx * 4 + 4];
                    acc[0] += p[0] as u32;
                    acc[1] += p[1] as u32;
                    acc[2] += p[2] as u32;
                    acc[3] += p[3] as u32;
                }
            }
            let di = x * 4;
            dst_row[di] = (acc[0] / 16) as u8;
            dst_row[di + 1] = (acc[1] / 16) as u8;
            dst_row[di + 2] = (acc[2] / 16) as u8;
            dst_row[di + 3] = (acc[3] / 16) as u8;
        }
    }
    let Some(image) = RgbaImage::from_raw(target_w, target_h, raw) else {
        return RgbaImage::new(1, 1);
    };
    let sigma = sigma.max(0.0);
    if sigma > 0.0 {
        image::imageops::fast_blur(&image, sigma)
    } else {
        image
    }
}

fn image_into_pixmap(image: RgbaImage) -> Pixmap {
    let (width, height) = image.dimensions();
    let raw = image.into_raw();
    let Some(size) = IntSize::from_wh(width, height) else {
        return Pixmap::new(1, 1).unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
    };
    Pixmap::from_vec(raw, size).unwrap_or_else(|| Pixmap::new(1, 1).unwrap())
}

pub(crate) fn blur_pixmap(source: &Pixmap, max_dim: u32, sigma: f32) -> Pixmap {
    image_into_pixmap(blur_image(source, max_dim, sigma))
}

pub(crate) fn blur_overview(source: &Pixmap, dark: bool) -> Pixmap {
    let width = source.width();
    let height = source.height();
    if width == 0 || height == 0 {
        return Pixmap::new(1, 1).unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
    }
    let max_dim = width.max(height);
    let (target_w, target_h) = if max_dim > 360 {
        let scale = 360.0 / max_dim as f32;
        (
            ((width as f32 * scale).round() as u32).max(1),
            ((height as f32 * scale).round() as u32).max(1),
        )
    } else {
        (width, height)
    };
    let sigma = (target_w.max(target_h) as f32 / 90.0).max(2.0);
    let blurred = blur_image(source, 360, sigma);
    let mut raw = blurred.into_raw();
    for px in raw.chunks_exact_mut(4) {
        if dark {
            px[0] = (px[0] as f32 * 0.80) as u8;
            px[1] = (px[1] as f32 * 0.80) as u8;
            px[2] = (px[2] as f32 * 0.80) as u8;
        } else {
            let wash = |value: u8| (value as f32 + (255.0 - value as f32) * 0.16) as u8;
            px[0] = wash(px[0]);
            px[1] = wash(px[1]);
            px[2] = wash(px[2]);
        }
    }
    let Some(size) = IntSize::from_wh(target_w, target_h) else {
        return Pixmap::new(1, 1).unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
    };
    Pixmap::from_vec(raw, size).unwrap_or_else(|| Pixmap::new(1, 1).unwrap())
}

pub(crate) fn release_canvas(canvas: &mut [u8]) {
    if canvas.is_empty() {
        return;
    }
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as usize;
    if page == 0 {
        return;
    }
    let start = canvas.as_mut_ptr() as usize & !(page - 1);
    let end = (canvas.as_mut_ptr() as usize + canvas.len() + page - 1) & !(page - 1);
    if end > start {
        unsafe {
            libc::madvise(start as *mut libc::c_void, end - start, libc::MADV_DONTNEED);
        }
    }
}

pub(crate) fn wallpaper_extension(path: &Path) -> String {
    path.extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_lowercase()
}

pub(crate) fn is_video_extension(ext: &str) -> bool {
    matches!(
        ext,
        "mp4"
            | "m4v"
            | "mkv"
            | "webm"
            | "mov"
            | "avi"
            | "ogv"
            | "mpg"
            | "mpeg"
            | "m2ts"
            | "mts"
            | "ts"
            | "3gp"
            | "3g2"
            | "flv"
            | "wmv"
            | "asf"
            | "vob"
            | "divx"
            | "f4v"
            | "rm"
            | "rmvb"
            | "mxf"
            | "m2v"
            | "m1v"
            | "apng"
    )
}

pub(crate) fn load_media(path: &str) -> Result<LoadedMedia, String> {
    load_media_with_overviews(path, true)
}

pub(crate) fn load_media_without_overviews(path: &str) -> Result<LoadedMedia, String> {
    load_media_with_overviews(path, false)
}

fn load_media_with_overviews(path: &str, overviews: bool) -> Result<LoadedMedia, String> {
    let file_path = Path::new(path);
    if !file_path.is_file() {
        return Err(format!("not a file: {}", path));
    }
    let ext = wallpaper_extension(file_path);
    if is_video_extension(&ext) {
        let (width, height) = probe_video(file_path)?;
        return Ok(LoadedMedia::Video { width, height });
    }
    if ext == "gif" {
        return load_animation(file_path, &ext, overviews);
    }
    if ext == "webp" {
        let file = File::open(file_path).map_err(|err| err.to_string())?;
        let decoder = WebPDecoder::new(BufReader::new(file)).map_err(|err| err.to_string())?;
        if decoder.has_animation() {
            return load_animation(file_path, &ext, overviews);
        }
    }
    let cache_path = decoded_cache_path(file_path);
    if let Some(cache) = cache_path.as_ref() {
        if let Some(pixmap) = read_cached_pixmap(cache) {
            return Ok(loaded_static(
                pixmap,
                path.to_string(),
                Some(cache.clone()),
                overviews,
            ));
        }
    }
    let bytes = fs::read(file_path).map_err(|err| err.to_string())?;
    let image = crate::artwork::decode_rgba(&bytes, true).map_err(|err| err.to_string())?;
    let image = maybe_downscale(image);
    let pixmap = rgba_into_pixmap(image).ok_or_else(|| "invalid image".to_string())?;
    if let Some(cache) = cache_path.as_ref() {
        write_cached_pixmap(cache, pixmap.width(), pixmap.height(), pixmap.data());
    }
    Ok(loaded_static(
        pixmap,
        path.to_string(),
        cache_path,
        overviews,
    ))
}

pub(crate) fn loaded_static(
    pixmap: Pixmap,
    source_path: String,
    cache_path: Option<PathBuf>,
    overviews: bool,
) -> LoadedMedia {
    let overview = if overviews {
        Some((
            blur_overview(&pixmap, true),
            blur_overview(&pixmap, false),
        ))
    } else {
        None
    };
    LoadedMedia::Static {
        pixmap,
        overview,
        cache_path,
        source_path,
    }
}

pub(crate) fn reload_static_pixmap(path: &str) -> Option<Pixmap> {
    match load_media_without_overviews(path).ok()? {
        LoadedMedia::Static { pixmap, .. } => Some(pixmap),
        _ => None,
    }
}

pub(crate) fn decoded_cache_path(file_path: &Path) -> Option<PathBuf> {
    let meta = fs::metadata(file_path).ok()?;
    let modified = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let mut hasher = Sha256::new();
    hasher.update(CACHE_VERSION.as_bytes());
    hasher.update(file_path.to_string_lossy().as_bytes());
    hasher.update(meta.len().to_le_bytes());
    hasher.update(modified.to_le_bytes());
    hasher.update(MAX_WIDTH.to_le_bytes());
    hasher.update(MAX_HEIGHT.to_le_bytes());
    let key = format!("{:x}", hasher.finalize());
    Some(
        crate::cache_dir()
            .join("sharkshell")
            .join("wallpaper-cache")
            .join(format!("{}.rgba", key)),
    )
}

pub(crate) fn read_cached_pixmap(path: &Path) -> Option<Pixmap> {
    let mut file = File::open(path).ok()?;
    let mut header = [0u8; 16];
    file.read_exact(&mut header).ok()?;
    if &header[..8] != CACHE_MAGIC {
        return None;
    }
    let width = u32::from_le_bytes(header[8..12].try_into().ok()?);
    let height = u32::from_le_bytes(header[12..16].try_into().ok()?);
    if width == 0 || height == 0 {
        return None;
    }
    let pixels_len = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
    let expected = pixels_len.checked_add(16)?;
    if file.metadata().ok()?.len() as usize != expected {
        return None;
    }
    let mut raw = vec![0u8; pixels_len];
    file.read_exact(&mut raw).ok()?;
    let size = IntSize::from_wh(width, height)?;
    Pixmap::from_vec(raw, size)
}

fn write_cached_pixmap(path: &Path, width: u32, height: u32, data: &[u8]) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let seq = CACHE_WRITE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("tmp-{}-{}", std::process::id(), seq));
    let result = (|| -> std::io::Result<()> {
        let mut file = File::create(&tmp)?;
        file.write_all(CACHE_MAGIC)?;
        file.write_all(&width.to_le_bytes())?;
        file.write_all(&height.to_le_bytes())?;
        file.write_all(data)?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

fn load_animation(path: &Path, ext: &str, overviews: bool) -> Result<LoadedMedia, String> {
    let file = File::open(path).map_err(|err| err.to_string())?;
    let reader = BufReader::new(file);
    let frames = if ext == "gif" {
        let decoder = GifDecoder::new(reader).map_err(|err| err.to_string())?;
        decoder
            .into_frames()
            .collect_frames()
            .map_err(|err| err.to_string())?
    } else {
        let decoder = WebPDecoder::new(reader).map_err(|err| err.to_string())?;
        decoder
            .into_frames()
            .collect_frames()
            .map_err(|err| err.to_string())?
    };
    if frames.is_empty() {
        return Err("animation has no frames".to_string());
    }
    let (width, height) = frames[0].buffer().dimensions();
    let (target_w, target_h) = fit_size(width, height);
    let mut pixmaps = Vec::with_capacity(frames.len());
    let mut delays = Vec::with_capacity(frames.len());
    for frame in frames {
        let delay: Duration = frame.delay().into();
        let delay = if delay.is_zero() {
            Duration::from_millis(100)
        } else {
            delay.max(Duration::from_millis(10))
        };
        let mut buffer = frame.into_buffer();
        if target_w != width || target_h != height {
            buffer = image::imageops::resize(&buffer, target_w, target_h, FilterType::Triangle);
        }
        let pixmap = rgba_into_pixmap(buffer).ok_or_else(|| "invalid frame".to_string())?;
        pixmaps.push(pixmap);
        delays.push(delay);
    }
    if pixmaps.len() == 1 {
        let pixmap = pixmaps.pop().unwrap();
        return Ok(loaded_static(
            pixmap,
            path.to_string_lossy().into_owned(),
            None,
            overviews,
        ));
    }
    Ok(LoadedMedia::Animated {
        frames: pixmaps,
        delays,
    })
}

pub(crate) fn fit_size(width: u32, height: u32) -> (u32, u32) {
    if width <= MAX_WIDTH && height <= MAX_HEIGHT {
        return (width.max(1), height.max(1));
    }
    let scale = (MAX_WIDTH as f64 / width as f64).min(MAX_HEIGHT as f64 / height as f64);
    (
        ((width as f64 * scale).round() as u32).max(1),
        ((height as f64 * scale).round() as u32).max(1),
    )
}

fn maybe_downscale(image: RgbaImage) -> RgbaImage {
    let (width, height) = image.dimensions();
    let (target_w, target_h) = fit_size(width, height);
    if target_w == width && target_h == height {
        return image;
    }
    image::imageops::resize(&image, target_w, target_h, FilterType::Triangle)
}

pub(crate) fn rgba_into_pixmap(image: RgbaImage) -> Option<Pixmap> {
    let (width, height) = image.dimensions();
    let mut raw = image.into_raw();
    let has_alpha = raw.chunks_exact(4).any(|px| px[3] != 255);
    if has_alpha {
        for px in raw.chunks_exact_mut(4) {
            let alpha = px[3] as u32;
            if alpha == 255 {
                continue;
            }
            px[0] = ((px[0] as u32 * alpha + 127) / 255) as u8;
            px[1] = ((px[1] as u32 * alpha + 127) / 255) as u8;
            px[2] = ((px[2] as u32 * alpha + 127) / 255) as u8;
        }
    }
    let size = IntSize::from_wh(width, height)?;
    Pixmap::from_vec(raw, size)
}

fn probe_video(path: &Path) -> Result<(u32, u32), String> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=p=0:s=x",
        ])
        .arg(path)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .map_err(|err| err.to_string())?;
    if !output.status.success() {
        return Err("ffprobe failed".to_string());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let line = line.trim();
        let mut parts = line.split('x');
        let width = parts.next().and_then(|v| v.parse::<u32>().ok());
        let height = parts.next().and_then(|v| v.parse::<u32>().ok());
        if let (Some(width), Some(height)) = (width, height) {
            if width > 0 && height > 0 {
                return Ok((width, height));
            }
        }
    }
    Err("could not determine video size".to_string())
}

pub(crate) fn video_decode_size(width: u32, height: u32) -> (u32, u32) {
    let (width, height) = fit_size(width, height);
    let even = |value: u32| (value.max(2) & !1).max(2);
    (even(width), even(height))
}

pub(crate) fn spawn_video<E: Send + 'static>(
    path: &str,
    width: u32,
    height: u32,
    generation: u64,
    tx: calloop::channel::Sender<E>,
    send: impl Fn(VideoEvent) -> E + Send + 'static,
    paused: std::sync::Arc<AtomicBool>,
    kill: std::sync::Arc<AtomicBool>,
) -> Result<Child, String> {
    let filter = format!(
        "scale={}:{}:flags=bilinear,fps={}",
        width, height, MAX_VIDEO_FPS
    );
    let mut child = Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-loglevel",
            "error",
            "-re",
            "-stream_loop",
            "-1",
            "-noautorotate",
            "-i",
            path,
            "-an",
            "-sn",
            "-dn",
            "-vf",
            &filter,
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| err.to_string())?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("ffmpeg stdout unavailable".to_string());
    };
    thread::spawn(move || {
        let frame_len = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        if frame_len == 0 {
            let _ = tx.send(send(VideoEvent::Exit(generation)));
            return;
        }
        let mut reader = BufReader::with_capacity(frame_len.min(1 << 20).max(64 * 1024), stdout);
        loop {
            while paused.load(Ordering::Relaxed) {
                if kill.load(Ordering::Relaxed) {
                    return;
                }
                thread::sleep(Duration::from_millis(20));
            }
            if kill.load(Ordering::Relaxed) {
                return;
            }
            let mut data = vec![0u8; frame_len];
            if reader.read_exact(&mut data).is_err() {
                break;
            }
            if kill.load(Ordering::Relaxed) {
                break;
            }
            if tx
                .send(send(VideoEvent::Frame(generation, width, height, data)))
                .is_err()
            {
                return;
            }
        }
        let _ = tx.send(send(VideoEvent::Exit(generation)));
    });
    Ok(child)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_extensions_are_detected() {
        assert!(is_video_extension("mp4"));
        assert!(is_video_extension("webm"));
        assert!(is_video_extension("apng"));
        assert!(!is_video_extension("gif"));
        assert!(!is_video_extension("png"));
    }

    #[test]
    fn cover_geometry_centers_and_clamps_position() {
        let (dx, dy, w, h) = cover_geometry(200.0, 100.0, 100.0, 100.0, 0.5, 0.5);
        assert_eq!(w, 200.0);
        assert_eq!(h, 200.0);
        assert_eq!(dx, 0.0);
        assert_eq!(dy, -50.0);
        let (_, top, _, _) = cover_geometry(200.0, 100.0, 100.0, 100.0, -1.0, -1.0);
        assert_eq!(top, 0.0);
        let (_, bottom, _, _) = cover_geometry(200.0, 100.0, 100.0, 100.0, 2.0, 2.0);
        assert_eq!(bottom, -100.0);
    }

    #[test]
    fn frame_delay_falls_back_and_clamps() {
        assert_eq!(
            frame_delay(&[], 0),
            Duration::from_millis(100)
        );
        assert_eq!(
            frame_delay(&[Duration::from_millis(1)], 0),
            Duration::from_millis(10)
        );
        assert_eq!(
            frame_delay(&[Duration::from_millis(50)], 0),
            Duration::from_millis(50)
        );
        assert_eq!(
            frame_delay(&[Duration::from_millis(50)], 2),
            Duration::from_millis(100)
        );
    }

    #[test]
    fn blur_dimensions_follow_max_dimension() {
        let source = Pixmap::new(64, 32).unwrap();
        let blurred = blur_pixmap(&source, 16, 2.0);
        assert_eq!(blurred.width(), 16);
        assert_eq!(blurred.height(), 8);
        let small = Pixmap::new(8, 6).unwrap();
        let unchanged = blur_pixmap(&small, 360, 1.0);
        assert_eq!(unchanged.width(), 8);
        assert_eq!(unchanged.height(), 6);
    }

    #[test]
    fn blur_handles_single_pixel_and_zero_sigma() {
        let source = Pixmap::new(1, 1).unwrap();
        let blurred = blur_pixmap(&source, 360, 0.0);
        assert_eq!(blurred.width(), 1);
        assert_eq!(blurred.height(), 1);
    }

    #[test]
    fn static_loader_skips_optional_overviews() {
        let plain = loaded_static(Pixmap::new(8, 8).unwrap(), "a".into(), None, false);
        match plain {
            LoadedMedia::Static { overview, .. } => assert!(overview.is_none()),
            _ => panic!("expected static media"),
        }
        let with_overviews = loaded_static(Pixmap::new(8, 8).unwrap(), "b".into(), None, true);
        match with_overviews {
            LoadedMedia::Static { overview, .. } => assert!(overview.is_some()),
            _ => panic!("expected static media"),
        }
    }

    #[test]
    fn animated_media_advances_on_pacing() {
        let frame = Rc::new(Pixmap::new(2, 2).unwrap());
        let start = Instant::now();
        let mut media = Media {
            kind: MediaKind::Animated {
                frames: vec![frame.clone(), frame],
                delays: vec![Duration::from_millis(40), Duration::from_millis(60)],
                index: 0,
                next_at: start + Duration::from_millis(40),
            },
            overview: None,
        };
        assert!(!media.advance_animation(start));
        assert!(media.advance_animation(start + Duration::from_millis(40)));
        let MediaKind::Animated { index, next_at, .. } = &media.kind else {
            panic!("expected animated media");
        };
        assert_eq!(*index, 1);
        assert_eq!(*next_at, start + Duration::from_millis(100));
    }
}
