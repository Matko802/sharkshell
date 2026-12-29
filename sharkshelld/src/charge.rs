use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const MIN_LIMIT: i64 = 40;
pub const MAX_LIMIT: i64 = 100;
const DEFAULT_ROOT: &str = "/sys/class/power_supply";

struct Device {
    end: PathBuf,
    start: Option<PathBuf>,
}

fn read_value(path: &Path) -> Option<i64> {
    let text = fs::read_to_string(path).ok()?;
    let value = text.trim().parse::<i64>().ok()?;
    (0..=100).contains(&value).then_some(value)
}

fn write_value(path: &Path, value: i64) -> bool {
    let Ok(mut file) = fs::OpenOptions::new().write(true).open(path) else {
        return false;
    };
    file.write_all(format!("{}\n", value).as_bytes()).is_ok()
}

fn find_device_in(root: &Path) -> Option<Device> {
    let mut entries: Vec<PathBuf> = fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for dir in entries {
        let kind = fs::read_to_string(dir.join("type")).unwrap_or_default();
        if kind.trim() != "Battery" {
            continue;
        }
        let end = dir.join("charge_control_end_threshold");
        if !end.is_file() {
            continue;
        }
        let start_path = dir.join("charge_control_start_threshold");
        let start = start_path.is_file().then_some(start_path);
        return Some(Device { end, start });
    }
    None
}

pub fn read_limit_in(root: &Path) -> Option<i64> {
    let device = find_device_in(root)?;
    read_value(&device.end)
}

pub fn read_limit() -> Option<i64> {
    read_limit_in(Path::new(DEFAULT_ROOT))
}

pub fn write_limit_in(root: &Path, percent: i64) -> Option<i64> {
    let target = percent.clamp(MIN_LIMIT, MAX_LIMIT);
    let device = find_device_in(root)?;
    if let Some(start_path) = device.start.as_ref() {
        if let Some(start) = read_value(start_path) {
            if start >= target {
                let next_start = (target - 5).max(0);
                if !write_value(start_path, next_start) {
                    return read_limit_in(root);
                }
            }
        }
    }
    if !write_value(&device.end, target) {
        return read_limit_in(root);
    }
    read_limit_in(root)
}

pub fn write_limit(percent: i64) -> Option<i64> {
    write_limit_in(Path::new(DEFAULT_ROOT), percent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "sharkshell-charge-{}-{}-{}",
            name,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn battery(root: &Path, name: &str, kind: &str, end: Option<i64>, start: Option<i64>) {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("type"), format!("{}\n", kind)).unwrap();
        if let Some(value) = end {
            fs::write(dir.join("charge_control_end_threshold"), format!("{}\n", value)).unwrap();
        }
        if let Some(value) = start {
            fs::write(dir.join("charge_control_start_threshold"), format!("{}\n", value)).unwrap();
        }
    }

    #[test]
    fn reads_end_threshold_from_battery() {
        let root = temp_root("read");
        battery(&root, "AC", "Mains", Some(80), None);
        battery(&root, "BAT0", "Battery", Some(80), None);
        assert_eq!(read_limit_in(&root), Some(80));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn returns_none_without_battery_threshold() {
        let root = temp_root("missing");
        battery(&root, "BAT0", "Battery", None, None);
        assert_eq!(read_limit_in(&root), None);
        assert_eq!(write_limit_in(&root, 80), None);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn writes_limit_and_keeps_start_below_end() {
        let root = temp_root("write");
        battery(&root, "BAT0", "Battery", Some(100), Some(95));
        assert_eq!(write_limit_in(&root, 80), Some(80));
        assert_eq!(
            read_value(&root.join("BAT0/charge_control_start_threshold")),
            Some(75)
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn clamps_limit_to_supported_ui_range() {
        let root = temp_root("clamp");
        battery(&root, "BAT0", "Battery", Some(100), None);
        assert_eq!(write_limit_in(&root, 10), Some(MIN_LIMIT));
        assert_eq!(write_limit_in(&root, 120), Some(MAX_LIMIT));
        fs::remove_dir_all(&root).unwrap();
    }
}
