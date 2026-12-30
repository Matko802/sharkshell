use std::fs;
use std::path::Path;
use std::sync::{mpsc, Mutex, OnceLock};
use std::thread;

const ROOT: &str = "/sys/class/leds";

static SENDER: OnceLock<Mutex<mpsc::Sender<f64>>> = OnceLock::new();

fn sender() -> &'static Mutex<mpsc::Sender<f64>> {
    SENDER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<f64>();
        thread::spawn(move || worker(rx));
        Mutex::new(tx)
    })
}

fn target_level(value: f64, max: i64) -> i64 {
    if max <= 0 {
        return 0;
    }
    ((max as f64 * value.clamp(0.0, 1.0)).round() as i64).clamp(0, max)
}

fn normalized_level(level: i64, max: i64) -> f64 {
    if max <= 0 || level < 0 {
        -1.0
    } else {
        (level as f64 / max as f64).clamp(0.0, 1.0)
    }
}

fn step_level(current: i64, max: i64, delta: i64) -> i64 {
    if max <= 0 {
        return 0;
    }
    (current + delta).clamp(0, max)
}

fn read_from(root: &Path) -> (bool, String, i64, i64) {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(_) => return (false, String::new(), -1, -1),
    };
    let mut candidates = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.contains("kbd_backlight") {
            continue;
        }
        let base = entry.path();
        let max = fs::read_to_string(base.join("max_brightness"))
            .ok()
            .and_then(|text| text.trim().parse::<i64>().ok())
            .unwrap_or(-1);
        if max <= 0 {
            continue;
        }
        let value = fs::read_to_string(base.join("brightness"))
            .ok()
            .and_then(|text| text.trim().parse::<i64>().ok())
            .unwrap_or(-1);
        if value < 0 {
            continue;
        }
        candidates.push((name, value, max));
    }
    candidates.sort_by(|left, right| left.0.cmp(&right.0));
    if let Some((name, value, max)) = candidates.into_iter().next() {
        return (true, name, value, max);
    }
    (false, String::new(), -1, -1)
}

pub fn read() -> (bool, String, i64, i64) {
    read_from(Path::new(ROOT))
}

pub fn available() -> bool {
    read().0
}

pub fn set(value: f64) {
    let value = if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let guard = sender().lock().unwrap_or_else(|error| error.into_inner());
    let _ = guard.send(value);
}

pub fn normalized_target(value: f64) -> Option<f64> {
    let (available, _device, _current, max) = read();
    if !available || max <= 0 {
        return None;
    }
    Some(normalized_level(target_level(value, max), max))
}

pub fn step(delta: i64) -> Option<f64> {
    let (available, _device, current, max) = read();
    if !available || max <= 0 || current < 0 {
        return None;
    }
    let next = step_level(current, max, delta);
    let normalized = normalized_level(next, max);
    set(normalized);
    Some(normalized)
}

pub fn restore_saved() -> Option<f64> {
    let doc = crate::settings::load();
    let saved = crate::settings::get_f64(&doc, "power", "keyboardBrightness")?;
    if !saved.is_finite() || saved < 0.0 {
        return None;
    }
    let normalized = normalized_target(saved)?;
    set(saved);
    Some(normalized)
}

fn worker(rx: mpsc::Receiver<f64>) {
    while let Ok(mut value) = rx.recv() {
        while let Ok(next) = rx.try_recv() {
            value = next;
        }
        apply(value);
    }
}

fn apply(value: f64) -> bool {
    let value = if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (available, device, _current, max) = read();
    if !available || device.is_empty() || max <= 0 {
        return false;
    }
    let target = target_level(value, max);
    let path = Path::new(ROOT).join(&device).join("brightness");
    if fs::write(&path, format!("{target}\n")).is_err() {
        return false;
    }
    let normalized = normalized_level(target, max);
    crate::settings::set_f64("power", "keyboardBrightness", normalized);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ID: AtomicU64 = AtomicU64::new(1);

    fn temp_root() -> PathBuf {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "sharkshell-kbd-test-{}-{}",
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn maps_fraction_to_level_and_back() {
        assert_eq!(target_level(0.0, 2), 0);
        assert_eq!(target_level(0.25, 2), 1);
        assert_eq!(target_level(0.5, 2), 1);
        assert_eq!(target_level(0.75, 2), 2);
        assert_eq!(target_level(1.0, 2), 2);
        assert_eq!(target_level(2.0, 2), 2);
        assert_eq!(target_level(-1.0, 2), 0);
        assert_eq!(target_level(0.5, 0), 0);
        assert!((normalized_level(1, 2) - 0.5).abs() < 0.0001);
        assert_eq!(normalized_level(2, 2), 1.0);
        assert_eq!(normalized_level(0, 2), 0.0);
        assert_eq!(normalized_level(1, 0), -1.0);
    }

    #[test]
    fn steps_clamp_between_off_and_max() {
        assert_eq!(step_level(0, 2, 1), 1);
        assert_eq!(step_level(1, 2, 1), 2);
        assert_eq!(step_level(2, 2, 1), 2);
        assert_eq!(step_level(2, 2, -1), 1);
        assert_eq!(step_level(1, 2, -1), 0);
        assert_eq!(step_level(0, 2, -1), 0);
        assert_eq!(step_level(1, 1, 1), 1);
        assert_eq!(step_level(5, 0, 1), 0);
    }

    #[test]
    fn finds_keyboard_backlight_led_and_ignores_other_leds() {
        let root = temp_root();
        fs::create_dir_all(root.join("input3::capslock")).unwrap();
        fs::write(root.join("input3::capslock/brightness"), "1\n").unwrap();
        fs::write(root.join("input3::capslock/max_brightness"), "1\n").unwrap();
        let kbd = root.join("tpacpi::kbd_backlight");
        fs::create_dir_all(&kbd).unwrap();
        fs::write(kbd.join("brightness"), "1\n").unwrap();
        fs::write(kbd.join("max_brightness"), "2\n").unwrap();
        let (available, device, value, max) = read_from(&root);
        assert!(available);
        assert_eq!(device, "tpacpi::kbd_backlight");
        assert_eq!(value, 1);
        assert_eq!(max, 2);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn reports_unavailable_without_keyboard_backlight() {
        let root = temp_root();
        fs::create_dir_all(root.join("input3::capslock")).unwrap();
        fs::write(root.join("input3::capslock/brightness"), "1\n").unwrap();
        fs::write(root.join("input3::capslock/max_brightness"), "1\n").unwrap();
        let (available, device, value, max) = read_from(&root);
        assert!(!available);
        assert!(device.is_empty());
        assert_eq!(value, -1);
        assert_eq!(max, -1);
        let _ = fs::remove_dir_all(&root);
    }
}
