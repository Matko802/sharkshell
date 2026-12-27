use std::env;
use std::ffi::{c_int, c_void};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::thread;
use std::time::Duration;

const MADV_DONTNEED: c_int = 4;
const STORE_PREFIX: &str = "/nix/store/";
const LOWMEM_LIB: &str = "libsharkshell-lowmem";

unsafe extern "C" {
    fn madvise(addr: *mut c_void, length: usize, advice: c_int) -> c_int;
}

struct Mapping {
    start: usize,
    end: usize,
    writable: bool,
    shared: bool,
    path: String,
    rss: u64,
    private_dirty: u64,
    shared_dirty: u64,
    accounted: bool,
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

fn drop_mapping(mapping: &Mapping) {
    if mapping.rss == 0 {
        return;
    }
    let is_shm = mapping.shared && mapping.path.contains("/memfd:wayland-shm");
    let is_store = !mapping.writable
        && mapping.private_dirty == 0
        && mapping.shared_dirty == 0
        && !mapping.accounted
        && is_store_path(&mapping.path);
    if is_shm || is_store {
        unsafe {
            madvise(
                mapping.start as *mut c_void,
                mapping.end - mapping.start,
                MADV_DONTNEED,
            );
        }
    }
}

fn drop_clean_mappings() {
    let Ok(file) = File::open("/proc/self/smaps") else {
        return;
    };
    let mut reader = BufReader::new(file);
    let mut line = String::new();
    let mut current: Option<Mapping> = None;

    loop {
        line.clear();
        let Ok(read) = reader.read_line(&mut line) else {
            break;
        };
        if read == 0 {
            break;
        }
        if let Some((start, end, perms, path)) = parse_header(&line) {
            if let Some(mapping) = current.take() {
                drop_mapping(&mapping);
            }
            let bytes = perms.as_bytes();
            current = Some(Mapping {
                start,
                end,
                writable: bytes.get(1) != Some(&b'-'),
                shared: bytes.get(3) == Some(&b's'),
                path: path.to_string(),
                rss: 0,
                private_dirty: 0,
                shared_dirty: 0,
                accounted: false,
            });
            continue;
        }
        let Some(mapping) = current.as_mut() else {
            continue;
        };
        if line.starts_with("Rss:") {
            mapping.rss = parse_kb(&line, "Rss:");
        } else if line.starts_with("Private_Dirty:") {
            mapping.private_dirty = parse_kb(&line, "Private_Dirty:");
        } else if line.starts_with("Shared_Dirty:") {
            mapping.shared_dirty = parse_kb(&line, "Shared_Dirty:");
        } else if line.starts_with("VmFlags:") {
            mapping.accounted = line.split_whitespace().any(|flag| flag == "ac");
            if let Some(mapping) = current.take() {
                drop_mapping(&mapping);
            }
        }
    }

    if let Some(mapping) = current {
        drop_mapping(&mapping);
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
    thread::sleep(Duration::from_millis(delay));

    loop {
        drop_clean_mappings();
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
