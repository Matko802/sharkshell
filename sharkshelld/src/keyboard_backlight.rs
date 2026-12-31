use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

const ROOT: &str = "/sys/class/leds";
const RESTORE_RETRY: Duration = Duration::from_secs(5);

static SENDER: OnceLock<Mutex<Sender<f64>>> = OnceLock::new();
static STATE: Mutex<ControlState> = Mutex::new(ControlState {
    screen_off: false,
    parked: None,
});

struct ControlState {
    screen_off: bool,
    parked: Option<f64>,
}

impl ControlState {
    fn enter_screen_off(&mut self, saved: Option<f64>, current: i64, max: i64) {
        self.screen_off = true;
        self.parked = if saved.is_none() && max > 0 && current >= 0 {
            Some(normalized_level(current, max))
        } else {
            None
        };
    }

    fn leave_screen_off(&mut self, saved: Option<f64>) -> Option<f64> {
        self.screen_off = false;
        let target = saved.or(self.parked);
        self.parked = None;
        target
    }

    fn effective_saved(&self, saved: Option<f64>) -> Option<f64> {
        saved.or_else(|| if self.screen_off { self.parked } else { None })
    }

    fn output(&self, normalized: f64) -> f64 {
        if self.screen_off {
            0.0
        } else {
            normalized
        }
    }
}

fn state_lock() -> MutexGuard<'static, ControlState> {
    STATE.lock().unwrap_or_else(|error| error.into_inner())
}

fn sender() -> &'static Mutex<Sender<f64>> {
    SENDER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<f64>();
        thread::spawn(move || worker(rx));
        Mutex::new(tx)
    })
}

fn clamp_unit(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn target_level(value: f64, max: i64) -> i64 {
    if max <= 0 {
        return 0;
    }
    ((max as f64 * clamp_unit(value)).round() as i64).clamp(0, max)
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

fn desired_level(saved: Option<f64>, current: i64, max: i64) -> i64 {
    match saved {
        Some(value) => target_level(value, max),
        None => current.clamp(0, max.max(0)),
    }
}

fn stepped_level(saved: Option<f64>, current: i64, max: i64, delta: i64) -> i64 {
    let base = desired_level(saved, current, max);
    step_level(base, max, delta)
}

fn needs_restore(saved: f64, actual: i64, max: i64) -> bool {
    target_level(saved, max) != actual.clamp(0, max.max(0))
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

fn saved_value() -> Option<f64> {
    let doc = crate::settings::load();
    let saved = crate::settings::get_f64(&doc, "power", "keyboardBrightness")?;
    if !saved.is_finite() || saved < 0.0 {
        return None;
    }
    Some(clamp_unit(saved))
}

fn persist(value: f64) {
    if saved_value().map_or(true, |saved| (saved - value).abs() > 1e-12) {
        crate::settings::set_f64("power", "keyboardBrightness", value);
    }
}

fn send(value: f64) {
    let guard = sender().lock().unwrap_or_else(|error| error.into_inner());
    let _ = guard.send(clamp_unit(value));
}

pub fn set(value: f64) -> Option<f64> {
    let mut state = state_lock();
    let value = clamp_unit(value);
    let (available, _device, _current, max) = read();
    if !available || max <= 0 {
        return None;
    }
    let normalized = normalized_level(target_level(value, max), max);
    persist(normalized);
    state.parked = None;
    send(state.output(normalized));
    Some(normalized)
}

pub fn step(delta: i64) -> Option<f64> {
    let mut state = state_lock();
    let (available, _device, current, max) = read();
    if !available || max <= 0 || current < 0 {
        return None;
    }
    let saved = state.effective_saved(saved_value());
    let next = stepped_level(saved, current, max, delta);
    let normalized = normalized_level(next, max);
    persist(normalized);
    state.parked = None;
    send(state.output(normalized));
    Some(normalized)
}

pub fn restore_saved() -> Option<f64> {
    let state = state_lock();
    let saved = saved_value()?;
    let (available, _device, _current, max) = read();
    if !available || max <= 0 {
        return None;
    }
    let normalized = normalized_level(target_level(saved, max), max);
    send(state.output(normalized));
    Some(normalized)
}

pub fn set_screen_off(off: bool) {
    let mut state = state_lock();
    if off == state.screen_off {
        return;
    }
    let (available, _device, current, max) = read();
    if off {
        state.enter_screen_off(saved_value(), current, max);
        send(0.0);
    } else if let Some(target) = state.leave_screen_off(saved_value()) {
        let normalized = if available && max > 0 {
            normalized_level(target_level(target, max), max)
        } else {
            target
        };
        send(normalized);
    }
}

pub fn status() -> (bool, f64) {
    let state = state_lock();
    let (available, _device, current, max) = read();
    if !available || max <= 0 || current < 0 {
        return (false, -1.0);
    }
    let saved = state.effective_saved(saved_value());
    let level = desired_level(saved, current, max);
    (true, normalized_level(level, max))
}

pub fn monitor() {
    let (tx, rx) = mpsc::channel::<()>();
    let led_events = crate::file_watch::watch_dir(Path::new(ROOT));
    let settings_events = crate::file_watch::watch_file(&crate::settings::settings_path());
    for source in [led_events, settings_events] {
        let tx = tx.clone();
        thread::spawn(move || {
            while source.recv().is_ok() {
                if tx.send(()).is_err() {
                    break;
                }
            }
        });
    }
    drop(tx);
    let mut last_retry: Option<Instant> = None;
    loop {
        let now = Instant::now();
        {
            let state = state_lock();
            let (available, _device, current, max) = read();
            let saved = if state.screen_off {
                Some(0.0)
            } else {
                saved_value()
            };
            if available && max > 0 && current >= 0 {
                if let Some(saved) = saved {
                    if needs_restore(saved, current, max) {
                        let retry = last_retry.map_or(true, |at| {
                            now.saturating_duration_since(at) >= RESTORE_RETRY
                        });
                        if retry {
                            let normalized = normalized_level(target_level(saved, max), max);
                            send(normalized);
                            last_retry = Some(now);
                        }
                    } else {
                        last_retry = None;
                    }
                } else {
                    last_retry = None;
                }
            } else {
                last_retry = None;
            }
        }
        let timeout = if last_retry.is_some() {
            RESTORE_RETRY
        } else {
            Duration::from_secs(30)
        };
        match rx.recv_timeout(timeout) {
            Ok(()) => {
                while rx.try_recv().is_ok() {}
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn worker(rx: Receiver<f64>) {
    while let Ok(mut value) = rx.recv() {
        while let Ok(next) = rx.try_recv() {
            value = next;
        }
        apply(value);
    }
}

fn write_sysfs(root: &Path, device: &str, target: i64) -> bool {
    fs::write(root.join(device).join("brightness"), format!("{target}\n")).is_ok()
}

fn fallback_write(device: &str, target: i64) -> bool {
    let bctl = Command::new("brightnessctl")
        .args([
            "--quiet",
            "--class=leds",
            "--device",
            device,
            "set",
            &target.to_string(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    if bctl {
        return true;
    }
    let status = Command::new("busctl")
        .args([
            "call",
            "org.freedesktop.login1",
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
            "SetBrightness",
            "ssu",
            "leds",
            device,
            &target.to_string(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    matches!(status, Ok(status) if status.success())
}

fn apply(value: f64) -> bool {
    let value = clamp_unit(value);
    let (available, device, _current, max) = read();
    if !available || device.is_empty() || max <= 0 {
        return false;
    }
    let target = target_level(value, max);
    if write_sysfs(Path::new(ROOT), &device, target) {
        return true;
    }
    fallback_write(&device, target)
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

    fn kbd_device(root: &Path, brightness: i64, max: i64) -> PathBuf {
        let kbd = root.join("tpacpi::kbd_backlight");
        fs::create_dir_all(&kbd).unwrap();
        fs::write(kbd.join("brightness"), format!("{brightness}\n")).unwrap();
        fs::write(kbd.join("max_brightness"), format!("{max}\n")).unwrap();
        kbd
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
    fn saved_target_survives_hardware_reset_and_drives_steps() {
        assert_eq!(desired_level(Some(0.5), 0, 2), 1);
        assert_eq!(desired_level(Some(1.0), 0, 2), 2);
        assert_eq!(desired_level(None, 1, 2), 1);
        assert_eq!(stepped_level(Some(0.5), 0, 2, 1), 2);
        assert_eq!(stepped_level(Some(0.5), 0, 2, -1), 0);
        assert_eq!(stepped_level(None, 0, 2, 1), 1);
        assert!(needs_restore(0.5, 0, 2));
        assert!(!needs_restore(0.5, 1, 2));
        assert!(needs_restore(0.0, 1, 2));
    }

    #[test]
    fn apply_writes_the_expected_hardware_level() {
        let root = temp_root();
        let kbd = kbd_device(&root, 0, 2);
        assert!(write_sysfs(&root, "tpacpi::kbd_backlight", 1));
        assert_eq!(
            fs::read_to_string(kbd.join("brightness")).unwrap().trim(),
            "1"
        );
        assert!(write_sysfs(&root, "tpacpi::kbd_backlight", 2));
        assert_eq!(
            fs::read_to_string(kbd.join("brightness")).unwrap().trim(),
            "2"
        );
        assert!(!write_sysfs(&root, "missing", 1));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn finds_keyboard_backlight_led_and_ignores_other_leds() {
        let root = temp_root();
        fs::create_dir_all(root.join("input3::capslock")).unwrap();
        fs::write(root.join("input3::capslock/brightness"), "1\n").unwrap();
        fs::write(root.join("input3::capslock/max_brightness"), "1\n").unwrap();
        kbd_device(&root, 1, 2);
        let (available, device, value, max) = read_from(&root);
        assert!(available);
        assert_eq!(device, "tpacpi::kbd_backlight");
        assert_eq!(value, 1);
        assert_eq!(max, 2);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn screen_off_turns_output_off_and_restores_parked_brightness() {
        let mut state = ControlState {
            screen_off: false,
            parked: None,
        };
        state.enter_screen_off(None, 2, 4);
        assert!(state.screen_off);
        assert_eq!(state.parked, Some(0.5));
        assert_eq!(state.output(0.5), 0.0);
        assert_eq!(state.effective_saved(None), Some(0.5));
        assert_eq!(state.leave_screen_off(None), Some(0.5));
        assert!(!state.screen_off);
        assert_eq!(state.parked, None);
        assert_eq!(state.output(0.5), 0.5);
    }

    #[test]
    fn screen_off_prefers_saved_setting_when_available() {
        let mut state = ControlState {
            screen_off: false,
            parked: None,
        };
        state.enter_screen_off(Some(0.25), 4, 4);
        assert_eq!(state.parked, None);
        assert_eq!(state.output(0.75), 0.0);
        assert_eq!(state.effective_saved(Some(0.25)), Some(0.25));
        assert_eq!(state.leave_screen_off(Some(0.25)), Some(0.25));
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
