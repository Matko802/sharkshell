use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use material_colors::color::Rgb as MaterialRgb;
use material_colors::dynamic_color::{MaterialDynamicColors, Variant};

use crate::artwork;

type Rgb = (u8, u8, u8);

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

fn url_host(url: &str) -> String {
    let rest = url.split_once("://").map(|(_, rest)| rest).unwrap_or("");
    let authority = rest.split('/').next().unwrap_or("");
    let host = authority.split(':').next().unwrap_or("");
    host.to_lowercase()
}

fn google_size_match(url: &str, eq: usize) -> Option<(usize, usize)> {
    let bytes = url.as_bytes();
    let mut pos = eq + 1;
    if pos >= bytes.len() {
        return None;
    }
    if bytes[pos] == b's' {
        let digits_start = pos + 1;
        let mut digits_end = digits_start;
        while digits_end < bytes.len() && bytes[digits_end].is_ascii_digit() {
            digits_end += 1;
        }
        if digits_end == digits_start {
            return None;
        }
        let end = url[digits_end..]
            .find(['?', '#'])
            .map(|offset| digits_end + offset)
            .unwrap_or(url.len());
        return Some((end, digits_end));
    }
    if bytes[pos] != b'w' {
        return None;
    }
    pos += 1;
    let digits_start = pos;
    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        pos += 1;
    }
    if pos == digits_start {
        return None;
    }
    let mut last_candidate: Option<usize> = None;
    while pos < bytes.len() && bytes[pos] == b'-' {
        if pos + 2 < bytes.len() && bytes[pos + 1] == b'h' && bytes[pos + 2].is_ascii_digit() {
            let mut end = pos + 3;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            last_candidate = Some(end);
        }
        if pos + 1 >= bytes.len() || matches!(bytes[pos + 1], b'-' | b'?' | b'#' | b'=') {
            break;
        }
        let mut seg_end = pos + 2;
        while seg_end < bytes.len() && !matches!(bytes[seg_end], b'-' | b'?' | b'#' | b'=') {
            seg_end += 1;
        }
        pos = seg_end;
    }
    let suffix_start = last_candidate?;
    let end = url[suffix_start..]
        .find(['?', '#'])
        .map(|offset| suffix_start + offset)
        .unwrap_or(url.len());
    Some((end, suffix_start))
}

fn google_artwork_size_suffix(url: &str) -> Option<(usize, usize, usize)> {
    for (eq, _) in url.match_indices('=') {
        if let Some((end, suffix_start)) = google_size_match(url, eq) {
            return Some((eq, end, suffix_start));
        }
    }
    None
}

fn rewrite_google_size(url: &str, start: usize, end: usize, suffix_start: usize) -> String {
    let suffix = &url[suffix_start..end];
    let size = if suffix.split('-').any(|part| part == "s") {
        "w256-h256"
    } else {
        "s256"
    };
    let mut out = String::with_capacity(url.len() + 8);
    out.push_str(&url[..start]);
    out.push('=');
    out.push_str(size);
    out.push_str(suffix);
    out.push_str(&url[end..]);
    out
}

fn youtube_video_path(source: &str) -> Option<(usize, usize, usize, usize)> {
    for (start, _) in source.match_indices('/') {
        let prefix_len = if source[start..].starts_with("/vi/") {
            4
        } else if source[start..].starts_with("/vi_webp/") {
            9
        } else {
            continue;
        };
        let id_start = start + prefix_len;
        let Some(slash_rel) = source[id_start..].find('/') else {
            continue;
        };
        let id_end = id_start + slash_rel;
        if id_end == id_start {
            continue;
        }
        let group1_end = id_end + 1;
        let rest = &source[group1_end..];
        let rendition_len = ["maxresdefault", "mqdefault", "hqdefault", "sddefault", "hq720"]
            .iter()
            .find(|name| rest.starts_with(**name))
            .map(|name| name.len());
        let Some(rendition_len) = rendition_len else {
            continue;
        };
        let ext_start = group1_end + rendition_len;
        let rest = &source[ext_start..];
        let ext_len = if rest.starts_with(".jpg") {
            4
        } else if rest.starts_with(".webp") {
            5
        } else {
            continue;
        };
        let end = ext_start + ext_len;
        if end == source.len() || matches!(source.as_bytes()[end], b'?' | b'#') {
            return Some((start, end, group1_end, ext_start));
        }
    }
    None
}

fn sized_artwork_url_256(url: &str) -> String {
    let host = url_host(url);
    let is_google = host.ends_with(".googleusercontent.com") || host.ends_with(".ggpht.com");
    let is_youtube = host == "i.ytimg.com" || host.ends_with(".ytimg.com");
    if !is_google && !is_youtube {
        return url.to_string();
    }
    let source_path = url.split(['#', '?']).next().unwrap_or("");
    if is_youtube && youtube_video_path(source_path).is_some() {
        let fragment = url.split_once('#').map(|(_, rest)| rest).unwrap_or("");
        if fragment.is_empty() {
            return source_path.to_string();
        }
        return format!("{}#{}", source_path, fragment);
    }
    if let Some((start, end, suffix_start)) = google_artwork_size_suffix(url) {
        return rewrite_google_size(url, start, end, suffix_start);
    }
    if !is_google {
        return url.to_string();
    }
    let index = url.find(['?', '#']).unwrap_or(url.len());
    format!("{}=s256{}", &url[..index], &url[index..])
}

fn artwork_color_source_url(url: &str) -> String {
    let source = sized_artwork_url_256(url);
    let host = url_host(&source);
    if host != "i.ytimg.com" && !host.ends_with(".ytimg.com") {
        return source;
    }
    let path_end = source.find(['?', '#']).unwrap_or(source.len());
    let path = &source[..path_end];
    let Some((start, end, group1_end, ext_start)) = youtube_video_path(path) else {
        return source;
    };
    let mut out = String::with_capacity(source.len() + 2);
    out.push_str(&source[..start]);
    out.push_str(&path[start..group1_end]);
    out.push_str("mqdefault");
    out.push_str(&path[ext_start..end]);
    out.push_str(&source[end..]);
    out
}

pub(crate) fn resolve_art(url: &str) -> Option<PathBuf> {
    if url.starts_with("http://") || url.starts_with("https://") {
        remote_art(&artwork_color_source_url(url))
    } else {
        local_art(url)
    }
}

pub(crate) fn resolve_media_art(url: &str) -> Option<PathBuf> {
    if url.starts_with("http://") || url.starts_with("https://") {
        remote_art(url)
    } else {
        local_art(url)
    }
}

fn select_artwork_seed(img: &image::RgbaImage) -> MaterialRgb {
    artwork::select_artwork_seed(img)
}

fn artwork_palette_style(seed: MaterialRgb) -> Variant {
    artwork::artwork_palette_style(seed)
}

fn variant_name(variant: Variant) -> &'static str {
    artwork::variant_name(variant)
}

fn seed_rgb(seed: &str) -> Option<MaterialRgb> {
    let value = seed.trim().trim_start_matches('#');
    if value.len() != 6 || !value.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return None;
    }
    let red = u8::from_str_radix(&value[0..2], 16).ok()?;
    let green = u8::from_str_radix(&value[2..4], 16).ok()?;
    let blue = u8::from_str_radix(&value[4..6], 16).ok()?;
    Some(MaterialRgb::new(red, green, blue))
}

fn palette_from_seed_rgb(seed: MaterialRgb) -> CoverPalette {
    let style = artwork_palette_style(seed);
    let scheme = artwork::dynamic_scheme(seed, style, true);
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

pub fn palette_from_seed(seed: &str) -> Option<CoverPalette> {
    Some(palette_from_seed_rgb(seed_rgb(seed)?))
}

fn palette_from_image(img: &image::RgbaImage) -> CoverPalette {
    palette_from_seed_rgb(select_artwork_seed(img))
}

pub struct CoverExtract {
    pub palette: CoverPalette,
    pub liquid_path: Option<String>,
    pub ratio: f64,
}

fn content_hash(bytes: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

fn liquid_cache_path(hash: u64) -> Option<PathBuf> {
    let dir = cache_dir()?.join("liquid");
    fs::create_dir_all(&dir).ok()?;
    Some(dir.join(format!("{:016x}.png", hash)))
}

fn liquid_cache_file(bytes: &[u8]) -> Option<PathBuf> {
    liquid_cache_path(content_hash(bytes))
}

fn palette_cache() -> &'static Mutex<HashMap<u64, (CoverPalette, f64)>> {
    static CACHE: OnceLock<Mutex<HashMap<u64, (CoverPalette, f64)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn image_ratio(img: &image::RgbaImage) -> f64 {
    if img.height() == 0 {
        1.0
    } else {
        f64::from(img.width()) / f64::from(img.height())
    }
}

fn write_liquid_texture(bytes: &[u8], img: &image::RgbaImage) -> Option<(String, f64)> {
    let path = liquid_cache_file(bytes)?;
    if !path.exists() {
        let texture = artwork::liquid_texture(img)?;
        let tmp = path.with_extension("tmp.png");
        if image::DynamicImage::ImageRgba8(texture.image)
            .save_with_format(&tmp, image::ImageFormat::Png)
            .is_err()
        {
            let _ = fs::remove_file(&tmp);
            return None;
        }
        if fs::rename(&tmp, &path).is_err() {
            let _ = fs::remove_file(&tmp);
            return None;
        }
        return Some((path.to_string_lossy().to_string(), texture.ratio));
    }
    Some((path.to_string_lossy().to_string(), image_ratio(img)))
}

pub fn extract_with_palette<F: FnOnce(&CoverPalette)>(url: &str, on_palette: F) -> Option<CoverExtract> {
    let path = resolve_art(url)?;
    let bytes = fs::read(&path).ok()?;
    let hash = content_hash(&bytes);
    let cached = palette_cache()
        .lock()
        .ok()
        .and_then(|cache| cache.get(&hash).cloned());
    if let Some((palette, ratio)) = cached {
        if let Some(liquid) = liquid_cache_path(hash) {
            if liquid.exists() {
                on_palette(&palette);
                return Some(CoverExtract {
                    palette,
                    liquid_path: Some(liquid.to_string_lossy().to_string()),
                    ratio,
                });
            }
        }
    }
    let img = match artwork::decode_rgba(&bytes, false) {
        Ok(img) => img,
        Err(_) => {
            if url.starts_with("http://") || url.starts_with("https://") {
                let _ = fs::remove_file(&path);
            }
            return None;
        }
    };
    let palette = palette_from_image(&img);
    on_palette(&palette);
    let liquid = write_liquid_texture(&bytes, &img);
    let ratio = liquid
        .as_ref()
        .map(|(_, ratio)| *ratio)
        .unwrap_or_else(|| image_ratio(&img));
    let liquid_path = liquid.map(|(path, _)| path);
    if let Ok(mut cache) = palette_cache().lock() {
        if cache.len() >= 64 {
            cache.clear();
        }
        cache.insert(hash, (palette.clone(), ratio));
    }
    Some(CoverExtract {
        palette,
        liquid_path,
        ratio,
    })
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
    fn palette_from_seed_matches_image_palette() {
        let img = solid(32, 32, (0xff, 0x00, 0x92));
        let from_image = palette_from_image(&img);
        let from_seed = palette_from_seed(&from_image.seed).unwrap();
        assert_eq!(from_seed.seed, from_image.seed);
        assert_eq!(from_seed.variant, from_image.variant);
        assert_eq!(from_seed.pair, from_image.pair);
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
    fn artwork_color_source_url_matches_metrolist() {
        assert_eq!(
            artwork_color_source_url("https://yt3.googleusercontent.com/X9Pkh9mzQ-wS7FhnzdrN9Ayuk6uPRZyyyvipVcZqCDDp1FzAxs5bK2PBpHnDM6VovBx1Jhl1Z_IeYLg=w544-h544-l90-rj"),
            "https://yt3.googleusercontent.com/X9Pkh9mzQ-wS7FhnzdrN9Ayuk6uPRZyyyvipVcZqCDDp1FzAxs5bK2PBpHnDM6VovBx1Jhl1Z_IeYLg=s256-l90-rj"
        );
        assert_eq!(
            artwork_color_source_url("https://yt3.googleusercontent.com/abc=s256-l90-rj"),
            "https://yt3.googleusercontent.com/abc=s256-l90-rj"
        );
        assert_eq!(
            artwork_color_source_url("https://yt3.googleusercontent.com/abc=w544-h544"),
            "https://yt3.googleusercontent.com/abc=s256"
        );
        assert_eq!(
            artwork_color_source_url("https://yt3.googleusercontent.com/abc=w544-h544-s-rj"),
            "https://yt3.googleusercontent.com/abc=w256-h256-s-rj"
        );
        assert_eq!(
            artwork_color_source_url("https://yt3.googleusercontent.com/abc?x=1#f"),
            "https://yt3.googleusercontent.com/abc=s256?x=1#f"
        );
        assert_eq!(
            artwork_color_source_url("https://i.ytimg.com/vi/abc/hqdefault.jpg?sqp=x"),
            "https://i.ytimg.com/vi/abc/mqdefault.jpg"
        );
        assert_eq!(
            artwork_color_source_url("https://i.ytimg.com/vi_webp/abc/maxresdefault.webp#f"),
            "https://i.ytimg.com/vi_webp/abc/mqdefault.webp#f"
        );
        assert_eq!(
            artwork_color_source_url("https://example.com/a=w544-h544-l90-rj"),
            "https://example.com/a=w544-h544-l90-rj"
        );
    }

    #[test]
    fn local_art_decodes_percent_escapes() {
        assert_eq!(percent_decode("a%20b%2Fc"), "a b/c");
        assert_eq!(local_art("file:///definitely-not-real%20cover.png"), None);
    }
}
