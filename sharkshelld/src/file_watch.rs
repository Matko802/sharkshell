use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

struct Subscriber {
    name: Option<Vec<u8>>,
    tx: Sender<()>,
}

struct Watch {
    dir: PathBuf,
    wd: i32,
    subs: Vec<Subscriber>,
}

struct Hub {
    fd: i32,
    wake_fd: i32,
    watches: HashMap<PathBuf, Watch>,
}

static HUB: OnceLock<Arc<Mutex<Hub>>> = OnceLock::new();

fn hub() -> &'static Arc<Mutex<Hub>> {
    HUB.get_or_init(|| {
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        let wake_fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        let hub = Arc::new(Mutex::new(Hub {
            fd,
            wake_fd,
            watches: HashMap::new(),
        }));
        let worker = hub.clone();
        thread::spawn(move || worker_loop(worker));
        hub
    })
}

fn wake_worker(hub: &Hub) {
    if hub.wake_fd < 0 {
        return;
    }
    let value: u64 = 1;
    unsafe {
        libc::write(
            hub.wake_fd,
            &value as *const u64 as *const libc::c_void,
            std::mem::size_of::<u64>(),
        );
    }
}

const MASK: u32 = libc::IN_CLOSE_WRITE
    | libc::IN_MODIFY
    | libc::IN_ATTRIB
    | libc::IN_CREATE
    | libc::IN_DELETE
    | libc::IN_MOVED_FROM
    | libc::IN_MOVED_TO
    | libc::IN_DELETE_SELF
    | libc::IN_MOVE_SELF;

fn add_watch(fd: i32, dir: &Path) -> i32 {
    if fd < 0 {
        return -1;
    }
    let Ok(path) = CString::new(dir.as_os_str().as_bytes()) else {
        return -1;
    };
    unsafe { libc::inotify_add_watch(fd, path.as_ptr(), MASK) }
}

fn ensure_watches(hub: &mut Hub) {
    let fd = hub.fd;
    for watch in hub.watches.values_mut() {
        if watch.wd < 0 {
            watch.wd = add_watch(fd, &watch.dir);
        }
    }
}

#[repr(C)]
struct InotifyEvent {
    wd: i32,
    mask: u32,
    cookie: u32,
    len: u32,
}

fn dispatch(hub: &mut Hub, bytes: &[u8]) {
    let mut offset = 0usize;
    while offset + std::mem::size_of::<InotifyEvent>() <= bytes.len() {
        let event = unsafe {
            std::ptr::read_unaligned(bytes.as_ptr().add(offset) as *const InotifyEvent)
        };
        let name_start = offset + std::mem::size_of::<InotifyEvent>();
        let name_end = (name_start + event.len as usize).min(bytes.len());
        let raw_name = &bytes[name_start.min(bytes.len())..name_end];
        let name = raw_name
            .iter()
            .position(|byte| *byte == 0)
            .map(|end| &raw_name[..end])
            .unwrap_or(raw_name);
        offset = name_start + event.len as usize;
        if event.mask & libc::IN_Q_OVERFLOW != 0 {
            for watch in hub.watches.values_mut() {
                watch.subs.retain(|sub| sub.tx.send(()).is_ok());
            }
            continue;
        }
        for watch in hub.watches.values_mut() {
            if watch.wd != event.wd {
                continue;
            }
            if event.mask & libc::IN_IGNORED != 0 {
                watch.wd = -1;
                continue;
            }
            watch.subs.retain(|sub| {
                let matched = match &sub.name {
                    Some(expected) => expected.as_slice() == name,
                    None => true,
                };
                if !matched {
                    return true;
                }
                sub.tx.send(()).is_ok()
            });
        }
    }
}

fn worker_loop(hub: Arc<Mutex<Hub>>) {
    let mut buf = [0u8; 4096];
    loop {
        let (fd, wake_fd, pending) = {
            let mut guard = hub.lock().unwrap_or_else(|error| error.into_inner());
            ensure_watches(&mut guard);
            let pending = guard.watches.values().any(|watch| watch.wd < 0);
            (guard.fd, guard.wake_fd, pending)
        };
        if fd < 0 {
            thread::sleep(std::time::Duration::from_millis(500));
            continue;
        }
        let mut fds = [
            libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: wake_fd,
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        let count = if wake_fd >= 0 { 2 } else { 1 };
        let timeout = if pending { 500 } else { -1 };
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), count, timeout) };
        if ready <= 0 {
            continue;
        }
        if count == 2 && fds[1].revents & libc::POLLIN != 0 {
            let mut value: u64 = 0;
            unsafe {
                libc::read(
                    wake_fd,
                    &mut value as *mut u64 as *mut libc::c_void,
                    std::mem::size_of::<u64>(),
                );
            }
        }
        if fds[0].revents & libc::POLLIN == 0 {
            continue;
        }
        let read = unsafe {
            libc::read(
                fd,
                buf.as_mut_ptr() as *mut libc::c_void,
                buf.len(),
            )
        };
        if read <= 0 {
            continue;
        }
        let mut guard = hub.lock().unwrap_or_else(|error| error.into_inner());
        dispatch(&mut guard, &buf[..read as usize]);
    }
}

pub struct WatchSink {
    tx: Sender<()>,
    keys: HashSet<(PathBuf, Option<Vec<u8>>)>,
}

impl WatchSink {
    pub fn new() -> (Self, Receiver<()>) {
        let (tx, rx) = mpsc::channel();
        (
            WatchSink {
                tx,
                keys: HashSet::new(),
            },
            rx,
        )
    }

    pub fn add_dir(&mut self, dir: &Path) {
        if !dir.is_dir() {
            return;
        }
        self.add(dir.to_path_buf(), None);
    }

    pub fn add_file(&mut self, path: &Path) {
        let parent = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        if !parent.is_dir() {
            return;
        }
        let name = path.file_name().map(|name| name.as_bytes().to_vec());
        self.add(parent, name);
    }

    fn add(&mut self, dir: PathBuf, name: Option<Vec<u8>>) {
        if !self.keys.insert((dir.clone(), name.clone())) {
            return;
        }
        let shared = hub();
        let mut guard = shared.lock().unwrap_or_else(|error| error.into_inner());
        if !guard.watches.contains_key(&dir) {
            let wd = add_watch(guard.fd, &dir);
            guard.watches.insert(
                dir.clone(),
                Watch {
                    dir: dir.clone(),
                    wd,
                    subs: Vec::new(),
                },
            );
        }
        if let Some(entry) = guard.watches.get_mut(&dir) {
            entry.subs.push(Subscriber {
                name,
                tx: self.tx.clone(),
            });
        }
        wake_worker(&guard);
    }
}

pub fn watch_dir(dir: &Path) -> Receiver<()> {
    watch(dir.to_path_buf(), None)
}

pub fn watch_file(path: &Path) -> Receiver<()> {
    let parent = path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let name = path.file_name().map(|name| name.as_bytes().to_vec());
    watch(parent, name)
}

fn watch(dir: PathBuf, name: Option<Vec<u8>>) -> Receiver<()> {
    let (tx, rx) = mpsc::channel();
    let shared = hub();
    let mut guard = shared.lock().unwrap_or_else(|error| error.into_inner());
    if !guard.watches.contains_key(&dir) {
        let wd = add_watch(guard.fd, &dir);
        guard.watches.insert(
            dir.clone(),
            Watch {
                dir: dir.clone(),
                wd,
                subs: Vec::new(),
            },
        );
    }
    if let Some(entry) = guard.watches.get_mut(&dir) {
        entry.subs.push(Subscriber { name, tx });
    }
    wake_worker(&guard);
    rx
}
