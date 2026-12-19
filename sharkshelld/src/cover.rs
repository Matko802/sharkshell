use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

use material_colors::color::Rgb as MaterialRgb;
use material_colors::dynamic_color::{
    DynamicScheme, MaterialDynamicColors, Platform, SpecVersion, Variant,
};
use material_colors::hct::Hct;
use material_colors::score::Score;

type Rgb = (u8, u8, u8);

const ARTWORK_FALLBACK_SEED: MaterialRgb = MaterialRgb::new(0x42, 0x85, 0xF4);

#[derive(Clone)]
pub struct CoverPalette {
    pub seed: String,
    pub variant: String,
    pub pair: (String, String),
}

fn hex_color(rgb: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb.0, rgb.1, rgb.2)
}

fn lum(c: Rgb) -> f32 {
    let (r, g, b) = (c.0 as f32, c.1 as f32, c.2 as f32);
    r * 0.299 + g * 0.587 + b * 0.114
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn local_art(url: &str) -> Option<PathBuf> {
    let p = if let Some(rest) = url.strip_prefix("file://") {
        let rest = rest.split(['?', '#']).next().unwrap_or(rest);
        let p = percent_decode(rest);
        if p.starts_with("localhost/") {
            format!("/{}", &p["localhost/".len()..])
        } else {
            p
        }
    } else if url.starts_with('/') {
        url.to_string()
    } else {
        return None;
    };
    let p = PathBuf::from(p);
    if p.exists() {
        Some(p)
    } else {
        None
    }
}

fn cache_dir() -> Option<PathBuf> {
    let base = std::env::var("XDG_CACHE_HOME")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var("HOME").ok().map(|h| PathBuf::from(h).join(".cache")))?;
    let dir = base.join("sharkshell").join("covers");
    fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

fn cache_file(url: &str) -> Option<PathBuf> {
    let dir = cache_dir()?;
    let mut h = DefaultHasher::new();
    url.hash(&mut h);
    let end = if url.ends_with(".png") || url.ends_with(".PNG") {
        "png"
    } else {
        "jpg"
    };
    Some(dir.join(format!("{:016x}.{}", h.finish(), end)))
}

fn remote_art(url: &str) -> Option<PathBuf> {
    let file = cache_file(url)?;
    if file.exists() {
        return Some(file);
    }
    let st = std::process::Command::new("curl")
        .args([
            "-fsSL",
            "--connect-timeout",
            "5",
            "-m",
            "15",
            "--max-filesize",
            "10000000",
            "--output",
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .arg(&file)
        .arg(url)
        .status()
        .ok()?;
    if !st.success() || !file.exists() {
        let _ = fs::remove_file(&file);
        return None;
    }
    Some(file)
}

fn resolve_art(url: &str) -> Option<PathBuf> {
    if url.starts_with("http://") || url.starts_with("https://") {
        remote_art(url)
    } else {
        local_art(url)
    }
}

fn select_artwork_seed(img: &image::RgbaImage) -> MaterialRgb {
    let w = img.width() as usize;
    let h = img.height() as usize;
    if w == 0 || h == 0 {
        return ARTWORK_FALLBACK_SEED;
    }
    let sample_w = w.min(128);
    let sample_h = h.min(128);
    let mut colors = indexmap::IndexMap::with_hasher(Default::default());
    for sy in 0..sample_h {
        let y = (sy * h / sample_h) as u32;
        for sx in 0..sample_w {
            let x = (sx * w / sample_w) as u32;
            let px = img.get_pixel(x, y).0;
            if px[3] < 128 {
                continue;
            }
            let rgb = MaterialRgb::new(px[0], px[1], px[2]);
            *colors.entry(rgb).or_insert(0u32) += 1;
        }
    }
    if colors.is_empty() {
        return ARTWORK_FALLBACK_SEED;
    }
    let ranked = Score::score(&colors, None, Some(ARTWORK_FALLBACK_SEED), None);
    ranked.first().copied().unwrap_or(ARTWORK_FALLBACK_SEED)
}

fn artwork_palette_style(seed: MaterialRgb) -> Variant {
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

fn variant_name(variant: Variant) -> &'static str {
    match variant {
        Variant::Monochrome => "monochrome",
        Variant::Neutral => "neutral",
        Variant::TonalSpot => "tonalspot",
        _ => "vibrant",
    }
}

fn palette_from_image(img: &image::RgbaImage) -> CoverPalette {
    let seed = select_artwork_seed(img);
    let style = artwork_palette_style(seed);
    let scheme = DynamicScheme::from_spec(
        Hct::new(seed),
        style,
        true,
        Some(0.0),
        Platform::Phone,
        SpecVersion::Spec2025,
    );
    let primary = MaterialDynamicColors::primary().get_rgb(&scheme);
    let container = MaterialDynamicColors::primary_container().get_rgb(&scheme);
    let a = (primary.red, primary.green, primary.blue);
    let b = (container.red, container.green, container.blue);
    let pair = if lum(a) <= lum(b) { (a, b) } else { (b, a) };
    CoverPalette {
        seed: hex_color((seed.red, seed.green, seed.blue)),
        variant: variant_name(style).to_string(),
        pair: (hex_color(pair.0), hex_color(pair.1)),
    }
}

pub fn extract(url: &str) -> Option<CoverPalette> {
    let path = resolve_art(url)?;
    let bytes = fs::read(&path).ok()?;
    let img = match image::load_from_memory(&bytes) {
        Ok(img) => img,
        Err(_) => {
            if url.starts_with("http://") || url.starts_with("https://") {
                let _ = fs::remove_file(&path);
            }
            return None;
        }
    };
    let img = img.to_rgba8();
    Some(palette_from_image(&img))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, c: Rgb) -> image::RgbaImage {
        let mut img = image::RgbaImage::new(w, h);
        for y in 0..h {
            for x in 0..w {
                img.put_pixel(x, y, image::Rgba([c.0, c.1, c.2, 255]));
            }
        }
        img
    }

    #[test]
    fn vivid_magenta_cover_matches_metrolist_pink_scheme() {
        let img = solid(32, 32, (0xff, 0x00, 0x92));
        let palette = palette_from_image(&img);
        assert_eq!(palette.seed, "#ff0092");
        assert_eq!(palette.variant, "vibrant");
        assert_eq!(palette.pair, ("#ff6ea9".into(), "#ff88b5".into()));
    }

    #[test]
    fn grayscale_cover_gets_metrolist_monochrome_pair() {
        let img = solid(16, 16, (128, 128, 128));
        let palette = palette_from_image(&img);
        assert_eq!(palette.seed, "#4285f4");
        assert_eq!(palette.variant, "monochrome");
        assert_eq!(palette.pair, ("#d4d4d4".into(), "#ffffff".into()));
    }

    #[test]
    fn transparent_cover_uses_metrolist_fallback_pair() {
        let img = image::RgbaImage::new(16, 16);
        let palette = palette_from_image(&img);
        assert_eq!(palette.seed, "#4285f4");
        assert_eq!(palette.variant, "monochrome");
        assert_eq!(palette.pair, ("#d4d4d4".into(), "#ffffff".into()));
    }

    #[test]
    fn local_art_decodes_percent_escapes() {
        assert_eq!(percent_decode("a%20b%2Fc"), "a b/c");
        assert_eq!(local_art("file:///definitely-not-real%20cover.png"), None);
    }
}
