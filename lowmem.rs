use std::env;
use std::ffi::{c_int, c_void};
use std::fs;
use std::thread;
use std::time::Duration;

const MADV_DONTNEED: c_int = 4;
const STORE_PREFIX: &str = "/nix/store/";
const LOWMEM_LIB: &str = "libsharkshell-lowmem";

unsafe extern "C" {
    fn madvise(addr: *mut c_void, length: usize, advice: c_int) -> c_int;
}

struct StoreRange {
    start: usize,
    end: usize,
    path: String,
}

fn parse_header(line: &str) -> Option<(usize, usize, &str, &str)> {
    let mut parts = line.splitn(6, ' ');
    let range = parts.next()?;
    let perms = parts.next()?;
    parts.next()?;
    parts.next()?;
    parts.next()?;
    let path = parts.next().unwrap_or("").trim();
    let (start, end) = range.split_once('-')?;
    Some((
        usize::from_str_radix(start, 16).ok()?,
        usize::from_str_radix(end, 16).ok()?,
        perms,
        path,
    ))
}

fn is_store_path(path: &str) -> bool {
    path.starts_with(STORE_PREFIX) && !path.contains(LOWMEM_LIB)
}

fn parse_kb(line: &str, prefix: &str) -> u64 {
    line.strip_prefix(prefix)
        .and_then(|value| value.split_whitespace().next())
        .and_then(|value| value.parse().ok())
        .unwrap_or(0)
}

fn read_store_ranges() -> Vec<StoreRange> {
    let Ok(content) = fs::read_to_string("/proc/self/smaps") else {
        return Vec::new();
    };
    let mut ranges = Vec::new();
    let mut current: Option<(usize, usize, bool, String, u64, u64)> = None;

    for line in content.lines() {
        if let Some((start, end, perms, path)) = parse_header(line) {
            if let Some((old_start, old_end, readable, old_path, private_dirty, shared_dirty)) = current.take() {
                if readable && private_dirty == 0 && shared_dirty == 0 && is_store_path(&old_path) {
                    ranges.push(StoreRange {
                        start: old_start,
                        end: old_end,
                        path: old_path,
                    });
                }
            }
            current = Some((
                start,
                end,
                perms.as_bytes().get(1) == Some(&b'-'),
                path.to_string(),
                0,
                0,
            ));
            continue;
        }

        let Some((_, _, _, _, private_dirty, shared_dirty)) = current.as_mut() else {
            continue;
        };
        if line.starts_with("Private_Dirty:") {
            *private_dirty = parse_kb(line, "Private_Dirty:");
        } else if line.starts_with("Shared_Dirty:") {
            *shared_dirty = parse_kb(line, "Shared_Dirty:");
        }
    }

    if let Some((start, end, readable, path, private_dirty, shared_dirty)) = current {
        if readable && private_dirty == 0 && shared_dirty == 0 && is_store_path(&path) {
            ranges.push(StoreRange { start, end, path });
        }
    }

    ranges
}

fn drop_mappings(store_ranges: &[StoreRange]) {
    let Ok(content) = fs::read_to_string("/proc/self/maps") else {
        return;
    };

    for line in content.lines() {
        let Some((start, end, perms, path)) = parse_header(line) else {
            continue;
        };
        let is_shm = perms.as_bytes().get(3) == Some(&b's') && path.contains("/memfd:wayland-shm");
        let is_store = perms.as_bytes().get(1) == Some(&b'-')
            && store_ranges
                .iter()
                .any(|range| range.start == start && range.end == end && range.path == path);
        if is_shm || is_store {
            unsafe {
                madvise(start as *mut c_void, end - start, MADV_DONTNEED);
            }
        }
    }
}

fn env_ms(name: &str, default: u64) -> u64 {
    env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

fn run() {
    let delay = env_ms("LOWMEM_DELAY_MS", 3000);
    let period = env_ms("LOWMEM_PERIOD_MS", 30000);
    let mut store_ranges = Vec::new();
    thread::sleep(Duration::from_millis(delay));

    let mut tick = 0u64;
    loop {
        if tick % 30 == 0 || store_ranges.is_empty() {
            store_ranges = read_store_ranges();
        }
        drop_mappings(&store_ranges);
        tick += 1;
        if period == 0 {
            break;
        }
        thread::sleep(Duration::from_millis(period));
    }
}

extern "C" fn init() {
    let is_target = fs::read_to_string("/proc/self/comm")
        .map(|name| name.trim() == "sharkshell-qs")
        .unwrap_or(false);
    if !is_target {
        return;
    }
    unsafe {
        env::remove_var("LD_PRELOAD");
    }
    let _ = thread::Builder::new()
        .name("sharkshell-lowmem".into())
        .spawn(run);
}

#[used]
#[unsafe(link_section = ".init_array")]
static INIT: extern "C" fn() = init;
