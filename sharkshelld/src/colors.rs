use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[path = "artwork.rs"]
mod artwork;

use image::{DynamicImage, RgbaImage};
use material_colors::blend;
use material_colors::color::Rgb;
use material_colors::contrast;
use material_colors::dynamic_color::{DynamicScheme, Variant};
use material_colors::hct::Hct;
use material_colors::utils::math::{
    difference_degrees, rotate_direction, sanitize_degrees_double,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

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

fn open_rgba(path: &Path) -> Result<RgbaImage, Box<dyn Error>> {
    artwork::decode_rgba(&fs::read(path)?, true)
}

pub const SCHEME_CACHE_VERSION: &str = "v5";

fn median_tone(image: &RgbaImage) -> f64 {
    let sampled = artwork::resample_artwork(image);
    let count = sampled.pixels().len();
    if count == 0 {
        return 0.0;
    }
    let mut red = Vec::with_capacity(count);
    let mut green = Vec::with_capacity(count);
    let mut blue = Vec::with_capacity(count);
    for pixel in sampled.pixels() {
        let [r, g, b, a] = pixel.0;
        if a < 128 {
            continue;
        }
        red.push(r);
        green.push(g);
        blue.push(b);
    }
    if red.is_empty() {
        return Hct::new(Rgb::new(0, 0, 0)).get_tone();
    }
    red.sort_unstable();
    green.sort_unstable();
    blue.sort_unstable();
    let mid = red.len() / 2;
    Hct::new(Rgb::new(red[mid], green[mid], blue[mid])).get_tone()
}

fn cached_seed(cache_dir: &Path) -> Option<Rgb> {
    let text = fs::read_to_string(cache_dir.join("score.json")).ok()?;
    let value = text.trim().parse::<u32>().ok()?;
    Some(Rgb::from_u32(value))
}

fn artwork_seed(source: &Path, cache_dir: &Path) -> Result<(Rgb, Option<RgbaImage>), Box<dyn Error>> {
    if let Some(seed) = cached_seed(cache_dir) {
        return Ok((seed, None));
    }
    let image = open_rgba(source)?;
    let seed = artwork::select_artwork_seed(&image);
    fs::create_dir_all(cache_dir)?;
    fs::write(cache_dir.join("score.json"), seed.as_argb_u32().to_string())?;
    Ok((seed, Some(image)))
}

fn score_hex(value: u32) -> String {
    hex_colour(Rgb::from_u32(value))
}

pub fn seed_hex_for_cached_image(wall_arg: &str, wall: &Path) -> Option<String> {
    let (scheme_cache, _) = cache_dirs();
    let wall_key = stable_source_key(wall_arg, wall).ok()?;
    let text = fs::read_to_string(
        scheme_cache
            .join(&wall_key)
            .join(SCHEME_CACHE_VERSION)
            .join("score.json"),
    )
    .ok()?;
    let value = text.trim().parse::<u32>().ok()?;
    Some(score_hex(value))
}

fn hex_to_rgb(hex: &str) -> Rgb {
    Rgb::from_u32(u32::from_str_radix(hex, 16).unwrap_or(0))
}

fn hex_to_hct(hex: &str) -> Hct {
    Hct::new(hex_to_rgb(hex))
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

fn theme_hue(base: f64, target: f64, amount: f64) -> f64 {
    let diff = difference_degrees(base, target);
    let rotation = (diff * amount).min(18.0);
    sanitize_degrees_double(base + rotation * rotate_direction(base, target))
}

fn contrast_tone(background_tone: f64, preferred: f64, ratio: f64, is_light: bool) -> f64 {
    if is_light {
        let ceiling = contrast::darker(background_tone, ratio).unwrap_or(0.0);
        preferred.min(ceiling)
    } else {
        let floor = contrast::lighter(background_tone, ratio).unwrap_or(100.0);
        preferred.max(floor)
    }
}

fn terminal_colours(
    scheme: &DynamicScheme,
    is_light: bool,
    variant: &str,
) -> [Hct; 16] {
    let background_tone = Hct::new(scheme.background()).get_tone();
    let normal_tone = contrast_tone(
        background_tone,
        if is_light { 42.0 } else { 68.0 },
        4.5,
        is_light,
    );
    let bright_tone = contrast_tone(
        background_tone,
        if is_light { 30.0 } else { 84.0 },
        6.0,
        is_light,
    );
    let chroma = if variant == "monochrome" {
        0.0
    } else if variant == "neutral" {
        18.0
    } else {
        52.0
    };
    let primary_hue = scheme.primary_palette.hue();
    let hues = [
        theme_hue(scheme.error_palette.hue(), primary_hue, 0.05),
        theme_hue(140.0, primary_hue, 0.12),
        theme_hue(85.0, primary_hue, 0.12),
        theme_hue(255.0, primary_hue, 0.12),
        theme_hue(315.0, primary_hue, 0.12),
        theme_hue(195.0, primary_hue, 0.12),
    ];
    let mut out = [Hct::default(); 16];
    let neutral_hue = scheme.neutral_palette.hue();
    let neutral_chroma = if variant == "monochrome" { 0.0 } else { 6.0 };
    let neutral_zero = if is_light {
        contrast_tone(background_tone, 26.0, 7.0, true)
    } else {
        24.0
    };
    let neutral_eight = if is_light {
        contrast_tone(background_tone, 44.0, 4.5, true)
    } else {
        50.0
    };
    let neutral_seven = if is_light {
        contrast_tone(background_tone, 38.0, 4.5, true)
    } else {
        78.0
    };
    let neutral_fifteen = if is_light {
        contrast_tone(background_tone, 20.0, 7.0, true)
    } else {
        96.0
    };
    out[0] = Hct::from(neutral_hue, neutral_chroma, neutral_zero);
    out[7] = Hct::from(neutral_hue, neutral_chroma, neutral_seven);
    out[8] = Hct::from(neutral_hue, neutral_chroma, neutral_eight);
    out[15] = Hct::from(neutral_hue, neutral_chroma, neutral_fifteen);
    for (index, hue) in hues.iter().enumerate() {
        out[index + 1] = Hct::from(*hue, chroma, normal_tone);
        out[index + 9] = Hct::from(*hue, chroma, bright_tone);
    }
    out
}

fn gen_scheme(
    mode: &str,
    variant: &str,
    flavour: &str,
    seed: Rgb,
) -> BTreeMap<String, String> {
    let is_light = mode == "light";
    let scheme = artwork::dynamic_scheme(seed, scheme_variant(variant), !is_light);
    let mut colors: BTreeMap<String, Hct> = dynamic_colours(&scheme)
        .into_iter()
        .map(|(name, color)| (name, Hct::new(color)))
        .collect();
    let key_color = colors["primary_paletteKeyColor"];
    let terminal = terminal_colours(&scheme, is_light, variant);
    for (i, value) in terminal.iter().enumerate() {
        colors.insert(format!("term{i}"), *value);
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
        "version": SCHEME_CACHE_VERSION,
        "flavour": flavour,
        "mode": mode,
        "variant": variant,
        "seed": seed,
        "colours": colours,
    })
}

pub fn scheme_from_seed(mode: &str, variant: &str, flavour: &str, seed: &str) -> Value {
    let seed = seed.trim().trim_start_matches('#').to_lowercase();
    let seed_rgb = hex_to_rgb(&seed);
    let colours = gen_scheme(mode, variant, flavour, seed_rgb);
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
    let cache_base = scheme_cache.join(&wall_key);
    let art_cache = cache_base.join(SCHEME_CACHE_VERSION);
    let wallpaper_dir = wallpaper_cache.join(&wall_key);
    let is_gif = wall
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.eq_ignore_ascii_case("gif"))
        .unwrap_or(false);
    let thumb_source = if is_gif {
        let first_frame = wallpaper_dir.join("first_frame.png");
        if !first_frame.exists() {
            let image = open_rgba(wall)?;
            fs::create_dir_all(&wallpaper_dir)?;
            DynamicImage::ImageRgba8(image).save(&first_frame)?;
        }
        first_frame
    } else {
        wall.to_path_buf()
    };
    let (seed, loaded) = artwork_seed(&thumb_source, &art_cache)?;
    let mut mode = mode_arg.to_string();
    let mut variant = variant_arg.to_string();
    if !no_smart && variant == "auto" {
        variant = artwork::variant_name(artwork::artwork_palette_style(seed)).to_string();
    }
    if variant == "auto" {
        variant = "tonalspot".into();
    }
    if mode == "auto" {
        if no_smart {
            mode = "dark".into();
        } else {
            let tone = match &loaded {
                Some(image) => median_tone(image),
                None => median_tone(&open_rgba(&thumb_source)?),
            };
            mode = if tone > 60.0 {
                "light".to_string()
            } else {
                "dark".to_string()
            };
        }
    }
    let flavour = if flavour_arg == "default" || flavour_arg == "hard" {
        flavour_arg
    } else {
        "default"
    };
    let cache_file = art_cache
        .join(&variant)
        .join(flavour)
        .join(format!("{mode}.json"));
    let seed_hex = score_hex(seed.as_argb_u32());
    if let Ok(text) = fs::read_to_string(&cache_file) {
        if let Ok(colours) = serde_json::from_str::<Value>(&text) {
            if colours.is_object() {
                return Ok(result(flavour, &mode, &variant, &seed_hex, colours));
            }
        }
    }
    let colours = gen_scheme(&mode, &variant, flavour, seed);
    if let Some(parent) = cache_file.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&cache_file, serde_json::to_string(&colours)?)?;
    Ok(result(
        flavour,
        &mode,
        &variant,
        &seed_hex,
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
