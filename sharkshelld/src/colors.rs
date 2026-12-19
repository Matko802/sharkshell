use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::fs::{self, File};
use std::io::{BufWriter, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageReader, RgbImage};
use jpeg_encoder::{ColorType, Encoder};
use material_colors::blend;
use material_colors::color::Rgb;
use material_colors::dislike::fix_if_disliked;
use material_colors::dynamic_color::{DynamicScheme, Platform, SpecVersion, Variant};
use material_colors::hct::Hct;
use material_colors::quantize::{Quantizer, QuantizerCelebi};
use material_colors::utils::math::{
    difference_degrees, rotate_direction, sanitize_degrees_double, sanitize_degrees_int,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const LIGHT_GRUVBOX: [&str; 16] = [
    "FDF9F3", "FF6188", "A9DC76", "FC9867", "FFD866", "F47FD4", "78DCE8", "333034", "121212",
    "FF6188", "A9DC76", "FC9867", "FFD866", "F47FD4", "78DCE8", "333034",
];

const DARK_GRUVBOX: [&str; 16] = [
    "282828", "CC241D", "98971A", "D79921", "458588", "B16286", "689D6A", "A89984", "928374",
    "FB4934", "B8BB26", "FABD2F", "83A598", "D3869B", "8EC07C", "EBDBB2",
];

const LIGHT_CATPPUCCIN: [&str; 14] = [
    "dc8a78", "dd7878", "ea76cb", "8839ef", "d20f39", "e64553", "fe640b", "df8e1d", "40a02b",
    "179299", "04a5e5", "209fb5", "1e66f5", "7287fd",
];

const DARK_CATPPUCCIN: [&str; 14] = [
    "f5e0dc", "f2cdcd", "f5c2e7", "cba6f7", "f38ba8", "eba0ac", "fab387", "f9e2af", "a6e3a1",
    "94e2d5", "89dceb", "74c7ec", "89b4fa", "b4befe",
];

const KCOLOURS: [(&str, &str); 5] = [
    ("klink", "2980b9"),
    ("kvisited", "9b59b6"),
    ("knegative", "da4453"),
    ("kneutral", "f67400"),
    ("kpositive", "27ae60"),
];

const COLOUR_NAMES: [&str; 14] = [
    "rosewater",
    "flamingo",
    "pink",
    "mauve",
    "red",
    "maroon",
    "peach",
    "yellow",
    "green",
    "teal",
    "sky",
    "sapphire",
    "blue",
    "lavender",
];

fn normalize_path_text(path: &str) -> String {
    let absolute = path.starts_with('/');
    let parts: Vec<&str> = path
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    let joined = parts.join("/");
    if absolute {
        if joined.is_empty() {
            "/".to_string()
        } else {
            format!("/{joined}")
        }
    } else if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    }
}

fn stable_source_key(wall_arg: &str, path: &Path) -> Result<String, Box<dyn Error>> {
    let st = fs::metadata(path)?;
    let mut hasher = Sha256::new();
    hasher.update(normalize_path_text(wall_arg).as_bytes());
    hasher.update(st.len().to_string().as_bytes());
    hasher.update(st.mtime().to_string().as_bytes());
    let mut file = File::open(path)?;
    let mut buf = [0u8; 1048576];
    let n = file.read(&mut buf)?;
    hasher.update(&buf[..n]);
    Ok(format!("{:x}", hasher.finalize()))
}

fn cache_dirs() -> (PathBuf, PathBuf) {
    let base = env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default()
                .join(".cache")
        });
    (
        base.join("sharkshell").join("schemes"),
        base.join("sharkshell").join("wallpapers"),
    )
}

fn open_rgb(path: &Path) -> Result<RgbImage, Box<dyn Error>> {
    let reader = ImageReader::open(path)?.with_guessed_format()?;
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder
        .orientation()
        .unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image.to_rgb8())
}

fn round_aspect<F>(number: f64, key: F) -> u32
where
    F: Fn(u32) -> f64,
{
    let floor = number.floor() as u32;
    let ceil = number.ceil() as u32;
    let chosen = if key(floor) <= key(ceil) { floor } else { ceil };
    chosen.max(1)
}

fn thumbnail_size(width: u32, height: u32, max_width: u32, max_height: u32) -> (u32, u32) {
    if max_width >= width && max_height >= height {
        return (width, height);
    }
    let aspect = f64::from(width) / f64::from(height);
    let mut x = max_width;
    let mut y = max_height;
    if f64::from(x) / f64::from(y) >= aspect {
        x = round_aspect(f64::from(y) * aspect, |candidate| {
            (aspect - f64::from(candidate) / f64::from(y)).abs()
        });
    } else {
        y = round_aspect(f64::from(x) / aspect, |candidate| {
            if candidate == 0 {
                0.0
            } else {
                (aspect - f64::from(x) / f64::from(candidate)).abs()
            }
        });
    }
    (x, y)
}

fn reduce_box(image: &RgbImage, factor_x: u32, factor_y: u32) -> RgbImage {
    let width = image.width().div_ceil(factor_x);
    let height = image.height().div_ceil(factor_y);
    let mut output = RgbImage::new(width, height);
    for oy in 0..height {
        let start_y = oy * factor_y;
        let end_y = (start_y + factor_y).min(image.height());
        for ox in 0..width {
            let start_x = ox * factor_x;
            let end_x = (start_x + factor_x).min(image.width());
            let mut sums = [0u64; 3];
            let mut count = 0u64;
            for y in start_y..end_y {
                for x in start_x..end_x {
                    let pixel = image.get_pixel(x, y).0;
                    sums[0] += u64::from(pixel[0]);
                    sums[1] += u64::from(pixel[1]);
                    sums[2] += u64::from(pixel[2]);
                    count += 1;
                }
            }
            let count = count.max(1);
            output.put_pixel(
                ox,
                oy,
                image::Rgb([
                    (sums[0] / count) as u8,
                    (sums[1] / count) as u8,
                    (sums[2] / count) as u8,
                ]),
            );
        }
    }
    output
}

fn pil_thumbnail(image: RgbImage, max_width: u32, max_height: u32) -> RgbImage {
    let (target_width, target_height) = thumbnail_size(
        image.width(),
        image.height(),
        max_width,
        max_height,
    );
    if (target_width, target_height) == (image.width(), image.height()) {
        return image;
    }
    let factor_x = (image.width() / target_width / 2).max(1);
    let factor_y = (image.height() / target_height / 2).max(1);
    let reduced = if factor_x > 1 || factor_y > 1 {
        reduce_box(&image, factor_x, factor_y)
    } else {
        image
    };
    DynamicImage::ImageRgb8(reduced)
        .resize_exact(target_width, target_height, FilterType::Triangle)
        .to_rgb8()
}

fn make_thumb(source: &Path, cache: &Path) -> Result<PathBuf, Box<dyn Error>> {
    let thumb = cache.join("thumbnail.jpg");
    if thumb.exists() {
        return Ok(thumb);
    }
    let image = pil_thumbnail(open_rgb(source)?, 128, 128);
    fs::create_dir_all(cache)?;
    let file = File::create(&thumb)?;
    let writer = BufWriter::new(file);
    let encoder = Encoder::new(writer, 75);
    encoder.encode(
        image.as_raw(),
        image.width() as u16,
        image.height() as u16,
        ColorType::Rgb,
    )?;
    Ok(thumb)
}

fn mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f64>() / values.len() as f64
    }
}

fn stddev(values: &[f64], mean_value: f64) -> f64 {
    if values.is_empty() {
        0.0
    } else {
        (values
            .iter()
            .map(|value| (value - mean_value).powi(2))
            .sum::<f64>()
            / values.len() as f64)
            .sqrt()
    }
}

fn colourfulness(image: &RgbImage) -> f64 {
    let mut rg_diffs = Vec::with_capacity(image.pixels().len());
    let mut yb_diffs = Vec::with_capacity(image.pixels().len());
    for pixel in image.pixels() {
        let [r, g, b] = pixel.0;
        let r = f64::from(r);
        let g = f64::from(g);
        let b = f64::from(b);
        rg_diffs.push((r - g).abs());
        yb_diffs.push((0.5 * (r + g) - b).abs());
    }
    let mean_rg = mean(&rg_diffs);
    let mean_yb = mean(&yb_diffs);
    let std_rg = stddev(&rg_diffs, mean_rg);
    let std_yb = stddev(&yb_diffs, mean_yb);
    (std_rg.powi(2) + std_yb.powi(2)).sqrt() + 0.3 * (mean_rg.powi(2) + mean_yb.powi(2)).sqrt()
}

fn get_variant(image: &RgbImage) -> &'static str {
    let value = colourfulness(image);
    if value < 10.0 {
        "neutral"
    } else if value < 20.0 {
        "content"
    } else {
        "tonalspot"
    }
}

fn median_pixel(image: &RgbImage) -> Rgb {
    let count = image.pixels().len();
    let mut red = Vec::with_capacity(count);
    let mut green = Vec::with_capacity(count);
    let mut blue = Vec::with_capacity(count);
    for pixel in image.pixels() {
        red.push(pixel.0[0]);
        green.push(pixel.0[1]);
        blue.push(pixel.0[2]);
    }
    red.sort_unstable();
    green.sort_unstable();
    blue.sort_unstable();
    let mid = count / 2;
    Rgb::new(red[mid], green[mid], blue[mid])
}

fn get_smart_opts(wall: &Path, cache: &Path) -> Result<(String, String), Box<dyn Error>> {
    let opts_cache = cache.join("smart.json");
    if let Ok(text) = fs::read_to_string(&opts_cache) {
        if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&text) {
            if let (Some(Value::String(mode)), Some(Value::String(variant))) =
                (map.get("mode"), map.get("variant"))
            {
                return Ok((mode.clone(), variant.clone()));
            }
        }
    }
    let thumb = make_thumb(wall, cache)?;
    let image = open_rgb(&thumb)?;
    let variant = get_variant(&image).to_string();
    let hct = Hct::new(median_pixel(&image));
    let mode = if hct.get_tone() > 60.0 {
        "light"
    } else {
        "dark"
    }
    .to_string();
    fs::create_dir_all(cache)?;
    fs::write(
        &opts_cache,
        serde_json::to_string(&json!({ "variant": variant, "mode": mode }))?,
    )?;
    Ok((mode, variant))
}

fn score_colors(colors: &[(Rgb, u32)], filter_enabled: bool) -> Option<Hct> {
    let mut colors_hct = Vec::with_capacity(colors.len());
    let mut hue_population = [0u64; 360];
    let mut population_sum = 0u64;
    for (rgb, population) in colors {
        let hct = Hct::new(*rgb);
        colors_hct.push(hct);
        let mut hue = hct.get_hue() as i32;
        if hue < 0 {
            hue = 0;
        }
        if hue > 359 {
            hue = 359;
        }
        hue_population[hue as usize] += u64::from(*population);
        population_sum += u64::from(*population);
    }
    if population_sum == 0 {
        return None;
    }
    let mut hue_excited_proportions = [0.0f64; 360];
    for (hue, population) in hue_population.iter().enumerate() {
        let proportion = *population as f64 / population_sum as f64;
        for i in (hue as i32 - 14)..(hue as i32 + 16) {
            let neighbor_hue = sanitize_degrees_int(i) as usize;
            hue_excited_proportions[neighbor_hue] += proportion;
        }
    }
    let mut scored = Vec::with_capacity(colors_hct.len());
    for hct in colors_hct {
        let hue = sanitize_degrees_int(hct.get_hue().round_ties_even() as i32) as usize;
        let proportion = hue_excited_proportions[hue];
        if filter_enabled && (hct.get_chroma() < 5.0 || proportion <= 0.01) {
            continue;
        }
        let proportion_score = proportion * 100.0 * 0.7;
        let chroma_weight = if hct.get_chroma() < 48.0 { 0.1 } else { 0.3 };
        let chroma_score = (hct.get_chroma() - 48.0) * chroma_weight;
        scored.push((hct, proportion_score + chroma_score));
    }
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut primary = None;
    for cutoff in (0..=20).rev() {
        for (hct, _) in &scored {
            if hct.get_chroma() > f64::from(cutoff) && hct.get_tone() > f64::from(cutoff * 3) {
                primary = Some(*hct);
                break;
            }
        }
        if primary.is_some() {
            break;
        }
    }
    match primary {
        Some(hct) => Some(fix_if_disliked(hct)),
        None if filter_enabled => score_colors(colors, false),
        None => None,
    }
}

fn score_image(thumb: &Path) -> Result<Hct, Box<dyn Error>> {
    let image = open_rgb(thumb)?;
    let pixels: Vec<Rgb> = image
        .pixels()
        .map(|pixel| Rgb::new(pixel.0[0], pixel.0[1], pixel.0[2]))
        .collect();
    let result = QuantizerCelebi::quantize(&pixels, 128);
    let colors: Vec<(Rgb, u32)> = result
        .color_to_count
        .iter()
        .map(|(color, count)| (*color, *count))
        .collect();
    Ok(score_colors(&colors, false).unwrap_or_else(|| Hct::new(Rgb::new(0, 0, 0))))
}

fn score_hex(value: u32) -> String {
    hex_colour(Rgb::from_u32(value))
}

fn get_score_for_image(thumb: &Path, cache_base: &Path) -> Result<(Hct, String), Box<dyn Error>> {
    let score_cache = cache_base.join("score.json");
    if let Ok(text) = fs::read_to_string(&score_cache) {
        if let Ok(value) = text.trim().parse::<u32>() {
            let rgb = Rgb::from_u32(value);
            return Ok((Hct::new(rgb), score_hex(value)));
        }
    }
    let score = score_image(thumb)?;
    let value = Rgb::from(score).as_argb_u32();
    fs::create_dir_all(cache_base)?;
    fs::write(&score_cache, value.to_string())?;
    Ok((score, score_hex(value)))
}

pub fn seed_hex_for_cached_image(wall_arg: &str, wall: &Path) -> Option<String> {
    let (scheme_cache, _) = cache_dirs();
    let wall_key = stable_source_key(wall_arg, wall).ok()?;
    let text = fs::read_to_string(scheme_cache.join(&wall_key).join("score.json")).ok()?;
    let value = text.trim().parse::<u32>().ok()?;
    Some(score_hex(value))
}

fn hex_to_hct(hex: &str) -> Hct {
    Hct::new(Rgb::from_u32(u32::from_str_radix(hex, 16).unwrap_or(0)))
}

fn lighten(color: Hct, amount: f64) -> Hct {
    let diff = (100.0 - color.get_tone()) * amount;
    Hct::from(
        color.get_hue(),
        color.get_chroma() + diff / 5.0,
        color.get_tone() + diff,
    )
}

fn darken(color: Hct, amount: f64) -> Hct {
    let diff = color.get_tone() * amount;
    Hct::from(
        color.get_hue(),
        color.get_chroma() - diff / 5.0,
        color.get_tone() - diff,
    )
}

fn grayscale(color: Hct, light: bool) -> Hct {
    let color = if light {
        darken(color, 0.35)
    } else {
        lighten(color, 0.65)
    };
    Hct::from(color.get_hue(), 0.0, color.get_tone())
}

fn harmonize(from: Hct, to: Hct, tone_boost: f64) -> Hct {
    let diff = difference_degrees(from.get_hue(), to.get_hue());
    let rotation = (diff * 0.8).min(100.0);
    let out_hue = sanitize_degrees_double(
        from.get_hue() + rotation * rotate_direction(from.get_hue(), to.get_hue()),
    );
    Hct::from(
        out_hue,
        from.get_chroma(),
        from.get_tone() * (1.0 + tone_boost),
    )
}

fn mix(a: Hct, b: Hct, weight: f64) -> Hct {
    Hct::new(blend::cam16_ucs(Rgb::from(a), Rgb::from(b), weight))
}

fn scheme_variant(variant: &str) -> Variant {
    match variant {
        "content" => Variant::Content,
        "expressive" => Variant::Expressive,
        "fidelity" => Variant::Fidelity,
        "fruitsalad" => Variant::FruitSalad,
        "monochrome" => Variant::Monochrome,
        "neutral" => Variant::Neutral,
        "rainbow" => Variant::Rainbow,
        "tonalspot" => Variant::TonalSpot,
        _ => Variant::Vibrant,
    }
}

fn dynamic_colours(scheme: &DynamicScheme) -> BTreeMap<String, Rgb> {
    let mut colors = BTreeMap::new();
    colors.insert("background".into(), scheme.background());
    colors.insert("onBackground".into(), scheme.on_background());
    colors.insert("surface".into(), scheme.surface());
    colors.insert("surfaceDim".into(), scheme.surface_dim());
    colors.insert("surfaceBright".into(), scheme.surface_bright());
    colors.insert(
        "surfaceContainerLowest".into(),
        scheme.surface_container_lowest(),
    );
    colors.insert(
        "surfaceContainerLow".into(),
        scheme.surface_container_low(),
    );
    colors.insert("surfaceContainer".into(), scheme.surface_container());
    colors.insert(
        "surfaceContainerHigh".into(),
        scheme.surface_container_high(),
    );
    colors.insert(
        "surfaceContainerHighest".into(),
        scheme.surface_container_highest(),
    );
    colors.insert("onSurface".into(), scheme.on_surface());
    colors.insert("surfaceVariant".into(), scheme.surface_variant());
    colors.insert("onSurfaceVariant".into(), scheme.on_surface_variant());
    colors.insert("outline".into(), scheme.outline());
    colors.insert("outlineVariant".into(), scheme.outline_variant());
    colors.insert("inverseSurface".into(), scheme.inverse_surface());
    colors.insert("inverseOnSurface".into(), scheme.inverse_on_surface());
    colors.insert("shadow".into(), scheme.shadow());
    colors.insert("scrim".into(), scheme.scrim());
    colors.insert("surfaceTint".into(), scheme.surface_tint());
    colors.insert("primary".into(), scheme.primary());
    colors.insert("primaryDim".into(), scheme.primary_dim());
    colors.insert("onPrimary".into(), scheme.on_primary());
    colors.insert("primaryContainer".into(), scheme.primary_container());
    colors.insert(
        "onPrimaryContainer".into(),
        scheme.on_primary_container(),
    );
    colors.insert("inversePrimary".into(), scheme.inverse_primary());
    colors.insert("primaryFixed".into(), scheme.primary_fixed());
    colors.insert("primaryFixedDim".into(), scheme.primary_fixed_dim());
    colors.insert("onPrimaryFixed".into(), scheme.on_primary_fixed());
    colors.insert(
        "onPrimaryFixedVariant".into(),
        scheme.on_primary_fixed_variant(),
    );
    colors.insert("secondary".into(), scheme.secondary());
    colors.insert("secondaryDim".into(), scheme.secondary_dim());
    colors.insert("onSecondary".into(), scheme.on_secondary());
    colors.insert(
        "secondaryContainer".into(),
        scheme.secondary_container(),
    );
    colors.insert(
        "onSecondaryContainer".into(),
        scheme.on_secondary_container(),
    );
    colors.insert("secondaryFixed".into(), scheme.secondary_fixed());
    colors.insert(
        "secondaryFixedDim".into(),
        scheme.secondary_fixed_dim(),
    );
    colors.insert("onSecondaryFixed".into(), scheme.on_secondary_fixed());
    colors.insert(
        "onSecondaryFixedVariant".into(),
        scheme.on_secondary_fixed_variant(),
    );
    colors.insert("tertiary".into(), scheme.tertiary());
    colors.insert("tertiaryDim".into(), scheme.tertiary_dim());
    colors.insert("onTertiary".into(), scheme.on_tertiary());
    colors.insert("tertiaryContainer".into(), scheme.tertiary_container());
    colors.insert(
        "onTertiaryContainer".into(),
        scheme.on_tertiary_container(),
    );
    colors.insert("tertiaryFixed".into(), scheme.tertiary_fixed());
    colors.insert("tertiaryFixedDim".into(), scheme.tertiary_fixed_dim());
    colors.insert("onTertiaryFixed".into(), scheme.on_tertiary_fixed());
    colors.insert(
        "onTertiaryFixedVariant".into(),
        scheme.on_tertiary_fixed_variant(),
    );
    colors.insert("error".into(), scheme.error());
    colors.insert("errorDim".into(), scheme.error_dim());
    colors.insert("onError".into(), scheme.on_error());
    colors.insert("errorContainer".into(), scheme.error_container());
    colors.insert(
        "onErrorContainer".into(),
        scheme.on_error_container(),
    );
    colors.insert(
        "primaryPaletteKeyColor".into(),
        scheme.primary_palette_key_color(),
    );
    colors.insert(
        "secondaryPaletteKeyColor".into(),
        scheme.secondary_palette_key_color(),
    );
    colors.insert(
        "tertiaryPaletteKeyColor".into(),
        scheme.tertiary_palette_key_color(),
    );
    colors.insert(
        "neutralPaletteKeyColor".into(),
        scheme.neutral_palette_key_color(),
    );
    colors.insert(
        "neutralVariantPaletteKeyColor".into(),
        scheme.neutral_variant_palette_key_color(),
    );
    colors.insert(
        "errorPaletteKeyColor".into(),
        scheme.error_palette_key_color(),
    );
    for color in ["primary", "secondary", "tertiary", "neutral"] {
        let source = format!("{color}PaletteKeyColor");
        let target = format!("{color}_paletteKeyColor");
        if let Some(value) = colors.get(&source).copied() {
            colors.insert(target, value);
        }
    }
    if let Some(value) = colors.get("neutralVariantPaletteKeyColor").copied() {
        colors.insert("neutral_variant_paletteKeyColor".into(), value);
    }
    colors
}

fn hex_colour(color: Rgb) -> String {
    format!("{:02x}{:02x}{:02x}", color.red, color.green, color.blue)
}

fn gen_scheme(
    mode: &str,
    variant: &str,
    flavour: &str,
    primary: Hct,
) -> BTreeMap<String, String> {
    let is_light = mode == "light";
    let scheme = DynamicScheme::from_spec(
        primary,
        scheme_variant(variant),
        !is_light,
        Some(0.0),
        Platform::Phone,
        SpecVersion::Spec2025,
    );
    let mut colors: BTreeMap<String, Hct> = dynamic_colours(&scheme)
        .into_iter()
        .map(|(name, color)| (name, Hct::new(color)))
        .collect();
    let key_color = colors["primary_paletteKeyColor"];
    let base_gruvbox = if is_light {
        &LIGHT_GRUVBOX
    } else {
        &DARK_GRUVBOX
    };
    for (i, hex) in base_gruvbox.iter().enumerate() {
        let hct = hex_to_hct(hex);
        let value = if variant == "monochrome" {
            grayscale(hct, is_light)
        } else {
            let boost = if i < 8 { 0.35 } else { 0.2 } * if is_light { -1.0 } else { 1.0 };
            harmonize(hct, key_color, boost)
        };
        colors.insert(format!("term{i}"), value);
    }
    let base_catppuccin = if is_light {
        &LIGHT_CATPPUCCIN
    } else {
        &DARK_CATPPUCCIN
    };
    for (i, hex) in base_catppuccin.iter().enumerate() {
        let hct = hex_to_hct(hex);
        let value = if variant == "monochrome" {
            grayscale(hct, is_light)
        } else {
            harmonize(hct, key_color, if is_light { -0.2 } else { 0.05 })
        };
        colors.insert(COLOUR_NAMES[i].to_string(), value);
    }
    let primary_color = colors["primary"];
    let fixed_variant = colors["onPrimaryFixedVariant"];
    for (name, hex) in KCOLOURS {
        let hct = hex_to_hct(hex);
        let mut value = harmonize(hct, primary_color, 0.1);
        let mut selection = harmonize(hct, fixed_variant, 0.1);
        if variant == "monochrome" {
            value = grayscale(value, is_light);
            selection = grayscale(selection, is_light);
        }
        colors.insert(name.to_string(), value);
        colors.insert(format!("{name}Selection"), selection);
    }
    if variant == "neutral" {
        for value in colors.values_mut() {
            *value = Hct::from(
                value.get_hue(),
                (value.get_chroma() - 15.0).max(0.0),
                value.get_tone(),
            );
        }
    }
    if flavour == "hard" {
        let mut targets = vec!["background".to_string()];
        targets.extend(
            colors
                .keys()
                .filter(|key| key.starts_with("surface"))
                .cloned(),
        );
        for key in targets {
            if let Some(value) = colors.get(&key).copied() {
                let value = if is_light {
                    lighten(value, 0.4)
                } else {
                    darken(value, 0.8)
                };
                colors.insert(key, value);
            }
        }
        let term = colors["term0"];
        colors.insert(
            "term0".into(),
            if is_light {
                lighten(term, 0.4)
            } else {
                darken(term, 0.9)
            },
        );
    }
    let on_background = colors["onBackground"];
    let on_surface_variant = colors["onSurfaceVariant"];
    let outline = colors["outline"];
    let surface = colors["surface"];
    colors.insert("text".into(), on_background);
    colors.insert("subtext1".into(), on_surface_variant);
    colors.insert("subtext0".into(), outline);
    for (name, weight) in [
        ("overlay2", 0.86),
        ("overlay1", 0.71),
        ("overlay0", 0.57),
        ("surface2", 0.43),
        ("surface1", 0.29),
        ("surface0", 0.14),
    ] {
        colors.insert(name.into(), mix(surface, outline, weight));
    }
    colors.insert("base".into(), surface);
    colors.insert("mantle".into(), darken(surface, 0.03));
    colors.insert("crust".into(), darken(surface, 0.05));
    if flavour == "hard" {
        for name in ["base", "mantle", "crust"] {
            if let Some(value) = colors.get(name).copied() {
                let value = if is_light {
                    lighten(value, 0.4)
                } else {
                    darken(value, 0.9)
                };
                colors.insert(name.into(), value);
            }
        }
        for i in 0..3 {
            for name in [format!("overlay{i}"), format!("surface{i}")] {
                if let Some(value) = colors.get(&name).copied() {
                    let value = if is_light {
                        lighten(value, 0.4)
                    } else {
                        darken(value, 0.8)
                    };
                    colors.insert(name, value);
                }
            }
        }
    }
    let mut out: BTreeMap<String, String> = colors
        .into_iter()
        .map(|(name, color)| (name, hex_colour(Rgb::from(color))))
        .collect();
    if is_light {
        out.insert("success".into(), "4F6354".into());
        out.insert("onSuccess".into(), "FFFFFF".into());
        out.insert("successContainer".into(), "D1E8D5".into());
        out.insert("onSuccessContainer".into(), "0C1F13".into());
    } else {
        out.insert("success".into(), "B5CCBA".into());
        out.insert("onSuccess".into(), "213528".into());
        out.insert("successContainer".into(), "374B3E".into());
        out.insert("onSuccessContainer".into(), "D1E9D6".into());
    }
    out
}

fn result(flavour: &str, mode: &str, variant: &str, seed: &str, colours: Value) -> Value {
    json!({
        "name": "dynamic",
        "flavour": flavour,
        "mode": mode,
        "variant": variant,
        "seed": seed,
        "colours": colours,
    })
}

pub fn scheme_from_seed(mode: &str, variant: &str, flavour: &str, seed: &str) -> Value {
    let seed = seed.trim().trim_start_matches('#').to_lowercase();
    let primary = hex_to_hct(&seed);
    let colours = gen_scheme(mode, variant, flavour, primary);
    result(
        flavour,
        mode,
        variant,
        &seed,
        serde_json::to_value(colours).unwrap_or(Value::Null),
    )
}

pub fn get_colours_for_wall(
    wall_arg: &str,
    wall: &Path,
    mode_arg: &str,
    variant_arg: &str,
    flavour_arg: &str,
    no_smart: bool,
) -> Result<Value, Box<dyn Error>> {
    let (scheme_cache, wallpaper_cache) = cache_dirs();
    let wall_key = stable_source_key(wall_arg, wall)?;
    let cache = wallpaper_cache.join(&wall_key);
    let mut mode = mode_arg.to_string();
    let mut variant = variant_arg.to_string();
    if !no_smart {
        let (smart_mode, smart_variant) = get_smart_opts(wall, &cache)?;
        if mode == "auto" {
            mode = smart_mode;
        }
        if variant == "auto" {
            variant = smart_variant;
        }
    }
    if mode == "auto" {
        mode = "dark".into();
    }
    if variant == "auto" {
        variant = "tonalspot".into();
    }
    let flavour = if flavour_arg == "default" || flavour_arg == "hard" {
        flavour_arg
    } else {
        "default"
    };
    let is_gif = wall
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.eq_ignore_ascii_case("gif"))
        .unwrap_or(false);
    let thumb_source = if is_gif {
        let first_frame = cache.join("first_frame.png");
        if !first_frame.exists() {
            let image = open_rgb(wall)?;
            fs::create_dir_all(&cache)?;
            DynamicImage::ImageRgb8(image).save(&first_frame)?;
        }
        first_frame
    } else {
        wall.to_path_buf()
    };
    let thumb = make_thumb(&thumb_source, &cache)?;
    let cache_base = scheme_cache.join(&wall_key);
    let cache_file = cache_base
        .join(&variant)
        .join(flavour)
        .join(format!("{mode}.json"));
    let (primary, seed) = get_score_for_image(&thumb, &cache_base)?;
    if let Ok(text) = fs::read_to_string(&cache_file) {
        if let Ok(colours) = serde_json::from_str::<Value>(&text) {
            if colours.is_object() {
                return Ok(result(flavour, &mode, &variant, &seed, colours));
            }
        }
    }
    let colours = gen_scheme(&mode, &variant, flavour, primary);
    if let Some(parent) = cache_file.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&cache_file, serde_json::to_string(&colours)?)?;
    Ok(result(
        flavour,
        &mode,
        &variant,
        &seed,
        serde_json::to_value(colours)?,
    ))
}

#[allow(dead_code)]
fn usage() {
    eprintln!(
        "usage: shark-colors WALLPAPER [--mode dark|light|auto] [--variant tonalspot|vibrant|expressive|fidelity|fruitsalad|monochrome|neutral|rainbow|content|auto] [--flavour default|hard] [--no-smart]"
    );
}

#[allow(dead_code)]
fn run() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut wallpaper: Option<String> = None;
    let mut mode = String::from("auto");
    let mut variant = String::from("auto");
    let mut flavour = String::from("default");
    let mut no_smart = false;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "-h" | "--help" => {
                usage();
                return Ok(());
            }
            "--no-smart" => no_smart = true,
            "--mode" => {
                index += 1;
                if index >= args.len() {
                    usage();
                    std::process::exit(2);
                }
                mode = args[index].clone();
            }
            "--variant" => {
                index += 1;
                if index >= args.len() {
                    usage();
                    std::process::exit(2);
                }
                variant = args[index].clone();
            }
            "--flavour" => {
                index += 1;
                if index >= args.len() {
                    usage();
                    std::process::exit(2);
                }
                flavour = args[index].clone();
            }
            value if value.starts_with("--mode=") => mode = value[7..].to_string(),
            value if value.starts_with("--variant=") => variant = value[10..].to_string(),
            value if value.starts_with("--flavour=") => flavour = value[10..].to_string(),
            value if value.starts_with('-') => {
                eprintln!("unrecognized arguments: {value}");
                std::process::exit(2);
            }
            value => {
                if wallpaper.is_some() {
                    eprintln!("unrecognized arguments: {value}");
                    std::process::exit(2);
                }
                wallpaper = Some(value.to_string());
            }
        }
        index += 1;
    }
    let Some(wallpaper) = wallpaper else {
        usage();
        std::process::exit(2);
    };
    let wall = Path::new(&wallpaper);
    if !wall.is_file() {
        eprintln!("wallpaper not found: {}", wall.display());
        std::process::exit(4);
    }
    let mode = if mode == "dark" || mode == "light" || mode == "auto" {
        mode
    } else {
        "auto".to_string()
    };
    let result = get_colours_for_wall(
        &wallpaper,
        wall,
        &mode,
        &variant,
        &flavour,
        no_smart,
    )?;
    print!("{}", serde_json::to_string(&result)?);
    Ok(())
}

#[allow(dead_code)]
fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
