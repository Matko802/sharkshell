use std::error::Error;

use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageReader, RgbaImage};
use material_colors::color::Rgb as MaterialRgb;
use material_colors::dynamic_color::{DynamicScheme, Platform, SpecVersion, Variant};
use material_colors::hct::Hct;
use material_colors::score::Score;

pub const ARTWORK_FALLBACK_SEED: MaterialRgb = MaterialRgb::new(0x42, 0x85, 0xF4);
pub const DEFAULT_THEME_SEED: MaterialRgb = MaterialRgb::new(0x67, 0x50, 0xA4);

fn is_jpeg(bytes: &[u8]) -> bool {
    bytes.len() >= 3 && bytes[0] == 0xff && bytes[1] == 0xd8 && bytes[2] == 0xff
}

fn decode_turbojpeg(bytes: &[u8]) -> Option<RgbaImage> {
    let img = turbojpeg::decompress(bytes, turbojpeg::PixelFormat::RGBA).ok()?;
    let width = u32::try_from(img.width).ok()?;
    let height = u32::try_from(img.height).ok()?;
    let row_bytes = width.checked_mul(4)? as usize;
    if img.pitch < row_bytes {
        return None;
    }
    let pixels = if img.pitch == row_bytes {
        img.pixels
    } else {
        let mut pixels = Vec::with_capacity(row_bytes.checked_mul(height as usize)?);
        for row in img.pixels.chunks_exact(img.pitch) {
            pixels.extend_from_slice(&row[..row_bytes]);
        }
        pixels
    };
    if pixels.len() != row_bytes * height as usize {
        return None;
    }
    RgbaImage::from_raw(width, height, pixels)
}

fn jpeg_orientation(bytes: &[u8]) -> Orientation {
    ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()
        .and_then(|reader| reader.into_decoder().ok())
        .and_then(|mut decoder| decoder.orientation().ok())
        .unwrap_or(Orientation::NoTransforms)
}

fn apply_orientation_rgba(img: RgbaImage, orientation: Orientation) -> RgbaImage {
    if orientation == Orientation::NoTransforms {
        img
    } else {
        let mut dynamic = DynamicImage::ImageRgba8(img);
        dynamic.apply_orientation(orientation);
        dynamic.to_rgba8()
    }
}

pub fn decode_rgba(bytes: &[u8], respect_orientation: bool) -> Result<RgbaImage, Box<dyn Error>> {
    if is_jpeg(bytes) {
        if let Some(img) = decode_turbojpeg(bytes) {
            let orientation = if respect_orientation {
                jpeg_orientation(bytes)
            } else {
                Orientation::NoTransforms
            };
            return Ok(apply_orientation_rgba(img, orientation));
        }
    }
    let reader = ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut decoder = reader.into_decoder()?;
    let orientation = if respect_orientation {
        decoder.orientation().unwrap_or(Orientation::NoTransforms)
    } else {
        Orientation::NoTransforms
    };
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image.to_rgba8())
}

pub fn resample_artwork(img: &RgbaImage) -> RgbaImage {
    let w = img.width();
    let h = img.height();
    if w == 0 || h == 0 {
        return img.clone();
    }
    let scale = (128.0 / f64::from(w)).min(128.0 / f64::from(h));
    let out_w = ((f64::from(w) * scale) as u32).max(1);
    let out_h = ((f64::from(h) * scale) as u32).max(1);
    if out_w == w && out_h == h {
        return img.clone();
    }
    let mut out = RgbaImage::new(out_w, out_h);
    for dy in 0..out_h {
        let sy = (((u64::from(dy) * 2 + 1) * u64::from(h) - 1) / (2 * u64::from(out_h))) as u32;
        for dx in 0..out_w {
            let sx = (((u64::from(dx) * 2 + 1) * u64::from(w) - 1) / (2 * u64::from(out_w))) as u32;
            out.put_pixel(dx, dy, *img.get_pixel(sx, sy));
        }
    }
    out
}

#[allow(dead_code)]
pub struct LiquidTexture {
    pub image: RgbaImage,
    pub ratio: f64,
}

#[allow(dead_code)]
pub fn liquid_texture(img: &RgbaImage) -> Option<LiquidTexture> {
    let w = img.width();
    let h = img.height();
    if w == 0 || h == 0 {
        return None;
    }
    let ratio = f64::from(w) / f64::from(h);
    let resized = image::imageops::resize(img, 128, 128, image::imageops::FilterType::Triangle);
    let mut canvas = RgbaImage::from_pixel(224, 224, image::Rgba([0, 0, 0, 0]));
    for y in 0..128 {
        for x in 0..128 {
            let px = resized.get_pixel(x, y).0;
            let r = f32::from(px[0]);
            let g = f32::from(px[1]);
            let b = f32::from(px[2]);
            let lum = 0.213 * r + 0.715 * g + 0.072 * b;
            let sr = (lum + (r - lum) * 2.5).round().clamp(0.0, 255.0) as u8;
            let sg = (lum + (g - lum) * 2.5).round().clamp(0.0, 255.0) as u8;
            let sb = (lum + (b - lum) * 2.5).round().clamp(0.0, 255.0) as u8;
            canvas.put_pixel(x + 48, y + 48, image::Rgba([sr, sg, sb, px[3]]));
        }
    }
    let mut premultiplied = canvas;
    for px in premultiplied.pixels_mut() {
        let alpha = f32::from(px.0[3]) / 255.0;
        px.0[0] = (f32::from(px.0[0]) * alpha).round() as u8;
        px.0[1] = (f32::from(px.0[1]) * alpha).round() as u8;
        px.0[2] = (f32::from(px.0[2]) * alpha).round() as u8;
    }
    let mut blurred = image::imageops::blur(&premultiplied, 11.0);
    for px in blurred.pixels_mut() {
        let alpha = px.0[3];
        if alpha == 0 {
            px.0[0] = 0;
            px.0[1] = 0;
            px.0[2] = 0;
        } else {
            let scale = 255.0 / f32::from(alpha);
            px.0[0] = (f32::from(px.0[0]) * scale).round().clamp(0.0, 255.0) as u8;
            px.0[1] = (f32::from(px.0[1]) * scale).round().clamp(0.0, 255.0) as u8;
            px.0[2] = (f32::from(px.0[2]) * scale).round().clamp(0.0, 255.0) as u8;
        }
    }
    Some(LiquidTexture {
        image: blurred,
        ratio,
    })
}

pub fn select_artwork_seed(img: &RgbaImage) -> MaterialRgb {
    let prepared = resample_artwork(img);
    let mut colors = indexmap::IndexMap::with_hasher(Default::default());
    for px in prepared.pixels() {
        if px.0[3] < 128 {
            continue;
        }
        let rgb = MaterialRgb::new(px.0[0], px.0[1], px.0[2]);
        *colors.entry(rgb).or_insert(0u32) += 1;
    }
    if colors.is_empty() {
        return ARTWORK_FALLBACK_SEED;
    }
    let ranked = Score::score(&colors, None, Some(ARTWORK_FALLBACK_SEED), None);
    ranked.first().copied().unwrap_or(ARTWORK_FALLBACK_SEED)
}

pub fn artwork_palette_style(seed: MaterialRgb) -> Variant {
    if seed == ARTWORK_FALLBACK_SEED {
        Variant::Monochrome
    } else {
        let chroma = Hct::new(seed).get_chroma();
        if chroma < 24.0 {
            Variant::Neutral
        } else if chroma < 48.0 {
            Variant::TonalSpot
        } else {
            Variant::Vibrant
        }
    }
}

pub fn variant_name(variant: Variant) -> &'static str {
    match variant {
        Variant::Monochrome => "monochrome",
        Variant::Neutral => "neutral",
        Variant::TonalSpot => "tonalspot",
        _ => "vibrant",
    }
}

fn linear_channel(channel: u8) -> f64 {
    let value = f64::from(channel) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(color: MaterialRgb) -> f64 {
    0.2126 * linear_channel(color.red)
        + 0.7152 * linear_channel(color.green)
        + 0.0722 * linear_channel(color.blue)
}

fn contrast_ratio(a: MaterialRgb, b: MaterialRgb) -> f64 {
    let a = luminance(a);
    let b = luminance(b);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn scheme_is_legible(scheme: &DynamicScheme, is_dark: bool) -> bool {
    (luminance(scheme.surface()) < luminance(scheme.on_surface())) == is_dark
        && contrast_ratio(scheme.on_surface(), scheme.surface()) >= 4.0
        && contrast_ratio(scheme.on_background(), scheme.background()) >= 4.0
        && contrast_ratio(scheme.on_surface(), scheme.surface_container_highest()) >= 4.0
        && contrast_ratio(scheme.on_primary(), scheme.primary()) >= 4.0
        && contrast_ratio(scheme.on_primary_container(), scheme.primary_container()) >= 4.0
        && contrast_ratio(scheme.on_secondary_container(), scheme.secondary_container()) >= 4.0
        && contrast_ratio(scheme.on_surface_variant(), scheme.surface()) >= 2.5
        && contrast_ratio(scheme.primary(), scheme.surface()) >= 2.5
}

fn build_scheme(seed: MaterialRgb, variant: Variant, is_dark: bool) -> DynamicScheme {
    DynamicScheme::from_spec(
        Hct::new(seed),
        variant,
        is_dark,
        Some(0.0),
        Platform::Phone,
        SpecVersion::Spec2025,
    )
}

pub fn dynamic_scheme(seed: MaterialRgb, variant: Variant, is_dark: bool) -> DynamicScheme {
    let scheme = build_scheme(seed, variant, is_dark);
    if seed == DEFAULT_THEME_SEED || scheme_is_legible(&scheme, is_dark) {
        return scheme;
    }
    build_scheme(DEFAULT_THEME_SEED, variant, is_dark)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, c: MaterialRgb) -> RgbaImage {
        let mut img = RgbaImage::new(w, h);
        for y in 0..h {
            for x in 0..w {
                img.put_pixel(x, y, image::Rgba([c.red, c.green, c.blue, 255]));
            }
        }
        img
    }

    fn hex(color: MaterialRgb) -> String {
        format!("{:02x}{:02x}{:02x}", color.red, color.green, color.blue)
    }

    #[test]
    fn resampling_matches_coil_exact_fit() {
        let sampled = resample_artwork(&solid(3, 1, MaterialRgb::new(200, 100, 50)));
        assert_eq!((sampled.width(), sampled.height()), (128, 42));
        let sampled = resample_artwork(&solid(100, 100, MaterialRgb::new(10, 20, 30)));
        assert_eq!((sampled.width(), sampled.height()), (128, 128));
    }

    #[test]
    fn resampling_matches_skia_nearest() {
        let mut img = RgbaImage::new(256, 256);
        for y in 0..256 {
            for x in 0..256 {
                img.put_pixel(x, y, image::Rgba([x as u8, y as u8, 0, 255]));
            }
        }
        let sampled = resample_artwork(&img);
        assert_eq!(sampled.get_pixel(0, 0).0, [0, 0, 0, 255]);
        assert_eq!(sampled.get_pixel(1, 0).0, [2, 0, 0, 255]);
        assert_eq!(sampled.get_pixel(0, 1).0, [0, 2, 0, 255]);
        let wide = RgbaImage::from_fn(300, 200, |x, y| image::Rgba([x as u8, y as u8, 0, 255]));
        let sampled = resample_artwork(&wide);
        assert_eq!((sampled.width(), sampled.height()), (128, 85));
        assert_eq!(sampled.get_pixel(0, 0).0, [1, 1, 0, 255]);
    }

    #[test]
    fn liquid_texture_has_padded_size_and_ratio() {
        let texture = liquid_texture(&solid(2, 1, MaterialRgb::new(255, 0, 0))).unwrap();
        assert_eq!((texture.image.width(), texture.image.height()), (224, 224));
        assert!((texture.ratio - 2.0).abs() < 1e-6);
        assert_eq!(texture.image.get_pixel(0, 0).0[3], 0);
        assert!(texture.image.get_pixel(112, 112).0[3] > 250);
    }

    #[test]
    fn jpeg_decode_matches_libjpeg_turbo() {
        let mut source = RgbaImage::new(16, 16);
        for y in 0..16 {
            for x in 0..16 {
                source.put_pixel(
                    x,
                    y,
                    image::Rgba([(x * 15) as u8, (y * 15) as u8, ((x + y) * 7) as u8, 255]),
                );
            }
        }
        let mut bytes = Vec::new();
        let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 87);
        encoder.encode_image(&source).unwrap();
        let decoded = decode_rgba(&bytes, false).unwrap();
        let reference = turbojpeg::decompress(&bytes, turbojpeg::PixelFormat::RGBA).unwrap();
        let mut pixels = Vec::new();
        for row in reference.pixels.chunks_exact(reference.pitch) {
            pixels.extend_from_slice(&row[..reference.width * 4]);
        }
        assert_eq!(decoded.as_raw(), &pixels);
    }

    #[test]
    fn palette_style_follows_metrolist_thresholds() {
        assert_eq!(artwork_palette_style(ARTWORK_FALLBACK_SEED), Variant::Monochrome);
        assert_eq!(
            artwork_palette_style(MaterialRgb::from(Hct::from(200.0, 10.0, 50.0))),
            Variant::Neutral
        );
        assert_eq!(
            artwork_palette_style(MaterialRgb::from(Hct::from(200.0, 32.0, 50.0))),
            Variant::TonalSpot
        );
        assert_eq!(
            artwork_palette_style(MaterialRgb::new(0xff, 0x00, 0x92)),
            Variant::Vibrant
        );
    }

    #[test]
    fn scheme_roles_match_material_reference() {
        let scheme = dynamic_scheme(
            MaterialRgb::new(0xff, 0x00, 0x92),
            Variant::Vibrant,
            true,
        );
        let roles = [
            ("primary", scheme.primary(), "ff88b5"),
            ("onPrimary", scheme.on_primary(), "610034"),
            ("primaryContainer", scheme.primary_container(), "ff6ea9"),
            ("onPrimaryContainer", scheme.on_primary_container(), "4b0027"),
            ("secondaryContainer", scheme.secondary_container(), "7b2164"),
            ("onSecondaryContainer", scheme.on_secondary_container(), "ffbde4"),
            ("background", scheme.background(), "210219"),
            ("onBackground", scheme.on_background(), "ffdcee"),
            ("surface", scheme.surface(), "210219"),
            ("onSurface", scheme.on_surface(), "ffdcee"),
            ("onSurfaceVariant", scheme.on_surface_variant(), "d09cba"),
            ("surfaceContainerHighest", scheme.surface_container_highest(), "431336"),
            ("outline", scheme.outline(), "966784"),
        ];
        for (name, value, expected) in roles {
            assert_eq!(hex(value), expected, "{name}");
        }
    }

    #[test]
    fn monochrome_fallback_seed_matches_material_reference() {
        let scheme = dynamic_scheme(ARTWORK_FALLBACK_SEED, Variant::Monochrome, true);
        let roles = [
            ("primary", scheme.primary(), "ffffff"),
            ("onPrimary", scheme.on_primary(), "1b1b1b"),
            ("primaryContainer", scheme.primary_container(), "d4d4d4"),
            ("background", scheme.background(), "131313"),
            ("onSurface", scheme.on_surface(), "e2e2e2"),
            ("outline", scheme.outline(), "919191"),
        ];
        for (name, value, expected) in roles {
            assert_eq!(hex(value), expected, "{name}");
        }
    }
}
