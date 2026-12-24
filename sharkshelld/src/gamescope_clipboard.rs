use std::collections::HashSet;
use std::env;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicI32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

const X11_PREFIX: &str = "/tmp/.X11-unix/X";

static TERMINATE_SIGNAL: AtomicI32 = AtomicI32::new(0);

extern "C" fn on_terminate_signal(signal: libc::c_int) {
    TERMINATE_SIGNAL.store(signal, Ordering::Relaxed);
}

fn state_dir() -> PathBuf {
    let base = env::var_os("XDG_STATE_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default()
                .join(".local/state")
        });
    base.join("sharkshell")
}

fn process_start_time(pid: u32) -> Option<u64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let close = stat.rfind(')')?;
    let fields = stat[close + 1..].split_whitespace();
    fields.skip(19).next()?.parse().ok()
}

fn newest_gamescope_pid() -> Option<u32> {
    let mut newest: Option<(u64, u32)> = None;
    for entry in fs::read_dir("/proc").ok()? {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => continue,
        };
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(comm) = fs::read_to_string(format!("/proc/{pid}/comm")) else {
            continue;
        };
        if comm.trim_end_matches('\n') != "gamescope-wl" {
            continue;
        }
        let Some(start) = process_start_time(pid) else {
            continue;
        };
        if newest.is_none_or(|(best_start, best_pid)| {
            start > best_start || (start == best_start && pid > best_pid)
        }) {
            newest = Some((start, pid));
        }
    }
    newest.map(|(_, pid)| pid)
}

fn socket_inodes(pid: u32) -> HashSet<u64> {
    let mut inodes = HashSet::new();
    let Ok(entries) = fs::read_dir(format!("/proc/{pid}/fd")) else {
        return inodes;
    };
    for entry in entries.flatten() {
        let Ok(target) = fs::read_link(entry.path()) else {
            continue;
        };
        let Some(text) = target.to_str() else {
            continue;
        };
        let Some(rest) = text.strip_prefix("socket:[") else {
            continue;
        };
        let Some(number) = rest.strip_suffix(']') else {
            continue;
        };
        if let Ok(inode) = number.parse::<u64>() {
            inodes.insert(inode);
        }
    }
    inodes
}

fn display_from_path(path: &str) -> Option<String> {
    let start = path.find(X11_PREFIX)? + X11_PREFIX.len();
    let digits: String = path[start..]
        .chars()
        .take_while(|character| character.is_ascii_digit())
        .collect();
    if digits.is_empty() {
        None
    } else {
        Some(format!(":{digits}"))
    }
}

fn gamescope_display() -> Option<String> {
    let pid = newest_gamescope_pid()?;
    let inodes = socket_inodes(pid);
    if inodes.is_empty() {
        return None;
    }
    let table = fs::read_to_string("/proc/net/unix").ok()?;
    for line in table.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 7 {
            continue;
        }
        let Ok(inode) = fields[6].parse::<u64>() else {
            continue;
        };
        if !inodes.contains(&inode) {
            continue;
        }
        let flags = u32::from_str_radix(fields[3], 16).unwrap_or(0);
        if flags & 0x10000 == 0 {
            continue;
        }
        if let Some(path) = fields.get(7) {
            if let Some(display) = display_from_path(path) {
                return Some(display);
            }
        }
    }
    None
}

fn capture_with_timeout(mut command: Command, timeout: Duration) -> Option<(Vec<u8>, bool)> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = command.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = stdout.read_to_end(&mut buffer);
        buffer
    });
    let deadline = Instant::now() + timeout;
    let success = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break false;
                }
                thread::sleep(Duration::from_millis(5));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let output = reader.join().unwrap_or_default();
    Some((output, success))
}

fn command_output(mut output: Vec<u8>) -> Vec<u8> {
    while output.last() == Some(&b'\n') {
        output.pop();
    }
    output
}

fn push_once() -> i32 {
    let mut host_command = Command::new("wl-paste");
    host_command.args(["--type", "text", "--no-newline"]);
    let host = match capture_with_timeout(host_command, Duration::from_secs(2)) {
        Some((output, _)) => command_output(output),
        None => Vec::new(),
    };
    if host.is_empty() {
        return 0;
    }
    let Some(display) = gamescope_display() else {
        return 0;
    };
    let mut guest_command = Command::new("xclip");
    guest_command
        .args(["-selection", "clipboard", "-o"])
        .env("DISPLAY", &display);
    let guest = match capture_with_timeout(guest_command, Duration::from_secs(2)) {
        Some((output, true)) => command_output(output),
        _ => Vec::new(),
    };
    if guest == host {
        return 0;
    }
    let host_size = host.len();
    let guest_size = guest.len();
    if host_size >= 8192 && guest_size > host_size && guest.starts_with(&host) {
        return 0;
    }
    let mut command = Command::new("xclip");
    command
        .args(["-selection", "clipboard", "-i"])
        .env("DISPLAY", &display)
        .stdin(Stdio::piped())
        .stderr(Stdio::null());
    match command.spawn() {
        Ok(mut child) => {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(&host);
            }
            match child.wait() {
                Ok(status) => status.code().unwrap_or(1),
                Err(_) => 1,
            }
        }
        Err(_) => 127,
    }
}

fn lock_for_push(lock_file: &Path) -> Option<File> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(lock_file)
        .ok()?;
    unsafe {
        libc::fcntl(file.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            return Some(file);
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::WouldBlock {
            return None;
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn push(lock_file: &Path) -> i32 {
    let Some(lock) = lock_for_push(lock_file) else {
        return 0;
    };
    let code = push_once();
    drop(lock);
    code
}

fn pid_alive(pid_file: &Path) -> bool {
    if !pid_file.is_file() {
        return false;
    }
    let Ok(contents) = fs::read_to_string(pid_file) else {
        return false;
    };
    let Ok(pid) = contents.trim_end_matches('\n').parse::<i32>() else {
        return false;
    };
    if pid <= 0 {
        return false;
    }
    unsafe { libc::kill(pid, 0) == 0 }
}

fn install_signal_handlers() {
    let handler = on_terminate_signal as extern "C" fn(libc::c_int) as *const () as libc::sighandler_t;
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        unsafe {
            libc::signal(signal, handler);
        }
    }
}

fn terminate_child(child: &mut std::process::Child) {
    unsafe {
        libc::kill(child.id() as libc::pid_t, libc::SIGTERM);
    }
    let deadline = Instant::now() + Duration::from_millis(200);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            _ if Instant::now() >= deadline => break,
            _ => thread::sleep(Duration::from_millis(5)),
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn start(pid_file: &Path, executable: &Path) -> i32 {
    if pid_alive(pid_file) {
        return 0;
    }
    TERMINATE_SIGNAL.store(0, Ordering::Relaxed);
    install_signal_handlers();
    let _ = fs::write(pid_file, format!("{}\n", std::process::id()));
    let mut command = Command::new("wl-paste");
    command
        .args(["--type", "text", "--no-newline", "--watch"])
        .arg(executable)
        .arg("--push")
        .stdin(Stdio::null());
    unsafe {
        command.pre_exec(|| {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            let _ = fs::remove_file(pid_file);
            eprintln!("gamescope-clipboard: failed to launch wl-paste: {error}");
            return 127;
        }
    };
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code().unwrap_or(1),
            Ok(None) => {
                let signal = TERMINATE_SIGNAL.load(Ordering::Relaxed);
                if signal != 0 {
                    terminate_child(&mut child);
                    break 128 + signal;
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => {
                terminate_child(&mut child);
                break 1;
            }
        }
    };
    let _ = fs::remove_file(pid_file);
    code
}

pub fn watch_gamescope() {
    let executable = env::current_exe()
        .ok()
        .map(|path| path.with_file_name("gamescope-clipboard"))
        .filter(|path| path.exists())
        .unwrap_or_else(|| PathBuf::from("gamescope-clipboard"));
    let mut child: Option<std::process::Child> = None;
    loop {
        if let Some(running) = child.as_mut() {
            if matches!(running.try_wait(), Ok(Some(_)) | Err(_)) {
                child = None;
            }
        }
        if newest_gamescope_pid().is_some() {
            if child.is_none() {
                let mut command = Command::new(&executable);
                command.args(["--start"]).stdin(Stdio::null());
                unsafe {
                    command.pre_exec(|| {
                        if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                            return Err(io::Error::last_os_error());
                        }
                        Ok(())
                    });
                }
                child = command.spawn().ok();
            }
        } else if let Some(mut running) = child.take() {
            terminate_child(&mut running);
        }
        thread::sleep(Duration::from_secs(2));
    }
}

fn main() {
    let args: Vec<OsString> = env::args_os().collect();
    let state = state_dir();
    let _ = fs::create_dir_all(&state);
    let pid_file = state.join("gamescope-clipboard.pid");
    let lock_file = state.join("gamescope-clipboard.lock");
    let code = match args.get(1).and_then(|arg| arg.to_str()) {
        Some("--push") => push(&lock_file),
        Some("--start") => {
            let executable = env::current_exe().ok().unwrap_or_else(|| {
                args.first()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("gamescope-clipboard"))
            });
            start(&pid_file, &executable)
        }
        _ => 0,
    };
    std::process::exit(code);
}
