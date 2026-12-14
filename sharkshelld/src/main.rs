use std::collections::{HashMap, HashSet};
use std::env;
use std::ffi::CString;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde_json::{json, Value};

type Clients = Arc<Mutex<Vec<UnixStream>>>;

#[derive(Default)]
struct SharedState {
    desktop: Option<Value>,
    stats: Option<Value>,
    net: Option<Value>,
}

struct Job {
    key: String,
    path: String,
    thumb: String,
    tmp: String,
    kind: String,
}

#[derive(PartialEq, Eq)]
enum ConfigKey {
    Path(PathBuf),
    Name(String),
}

#[derive(PartialEq, Eq)]
struct ShellKey {
    session: Option<String>,
    config: ConfigKey,
}

const CLIENT_COMMANDS: [&str; 5] = ["ipc", "kill", "list", "log", "msg"];

fn is_client_command(args: &[String]) -> bool {
    args.iter().any(|arg| {
        arg == "--help"
            || arg == "-h"
            || arg == "--version"
            || arg == "-V"
            || CLIENT_COMMANDS.contains(&arg.as_str())
    })
}

fn default_config(envs: &HashMap<String, String>) -> PathBuf {
    let base = envs
        .get("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(envs.get("HOME").map(String::as_str).unwrap_or(""))
                .join(".config")
        });
    base.join("quickshell")
}

fn session_key(envs: &HashMap<String, String>) -> Option<String> {
    envs.get("XDG_SESSION_ID")
        .filter(|value| !value.is_empty())
        .or_else(|| envs.get("WAYLAND_DISPLAY").filter(|value| !value.is_empty()))
        .cloned()
}

fn parse_key(args: &[String], cwd: &Path, envs: &HashMap<String, String>) -> ShellKey {
    let mut path: Option<String> = None;
    let mut name: Option<String> = None;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if arg == "-p" || arg == "--path" {
            if let Some(value) = args.get(index + 1) {
                path = Some(value.clone());
                index += 2;
                continue;
            }
        } else if let Some(value) = arg.strip_prefix("--path=") {
            path = Some(value.to_string());
        } else if arg == "-c" || arg == "--config" {
            if let Some(value) = args.get(index + 1) {
                name = Some(value.clone());
                index += 2;
                continue;
            }
        } else if let Some(value) = arg.strip_prefix("--config=") {
            name = Some(value.to_string());
        }
        index += 1;
    }
    if path.is_none() {
        path = envs
            .get("QS_CONFIG_PATH")
            .filter(|value| !value.is_empty())
            .cloned();
    }
    if name.is_none() {
        name = envs
            .get("QS_CONFIG_NAME")
            .filter(|value| !value.is_empty())
            .cloned();
    }
    let config = if let Some(path) = path {
        let path = Path::new(&path);
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            cwd.join(path)
        };
        ConfigKey::Path(fs::canonicalize(&absolute).unwrap_or(absolute))
    } else if let Some(name) = name {
        ConfigKey::Name(name)
    } else {
        let fallback = default_config(envs);
        ConfigKey::Path(fs::canonicalize(&fallback).unwrap_or(fallback))
    };
    ShellKey {
        session: session_key(envs),
        config,
    }
}

fn proc_envs(pid: u32) -> HashMap<String, String> {
    let mut envs = HashMap::new();
    if let Ok(data) = fs::read(format!("/proc/{pid}/environ")) {
        for item in data.split(|byte| *byte == 0) {
            if let Some(index) = item.iter().position(|byte| *byte == b'=') {
                envs.insert(
                    String::from_utf8_lossy(&item[..index]).into_owned(),
                    String::from_utf8_lossy(&item[index + 1..]).into_owned(),
                );
            }
        }
    }
    envs
}

fn process_key(pid: u32) -> Option<ShellKey> {
    let meta = fs::metadata(format!("/proc/{pid}")).ok()?;
    if meta.uid() != unsafe { libc::getuid() } {
        return None;
    }
    let cmdline = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let mut parts = cmdline
        .split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).into_owned());
    let argv0 = parts.next()?;
    let name = Path::new(&argv0).file_name()?.to_str()?;
    if name != "sharkshell" && name != "quickshell" {
        return None;
    }
    let args: Vec<String> = parts.collect();
    if is_client_command(&args) {
        return None;
    }
    let cwd = fs::read_link(format!("/proc/{pid}/cwd")).unwrap_or_else(|_| PathBuf::from("/"));
    Some(parse_key(&args, &cwd, &proc_envs(pid)))
}

fn process_alive(pid: u32) -> bool {
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

fn shell_executable(argv0: &str) -> PathBuf {
    let path = Path::new(argv0);
    if path.components().count() > 1 {
        if let Some(dir) = path.parent() {
            for candidate in [dir.join("sharkshell-ui"), dir.join("../libexec/sharkshell-ui")] {
                if candidate.exists() {
                    return candidate;
                }
            }
            return dir.join("sharkshell-ui");
        }
        PathBuf::from("sharkshell-ui")
    } else {
        env::var_os("PATH")
            .and_then(|value| {
                env::split_paths(&value)
                    .map(|dir| dir.join("sharkshell-ui"))
                    .find(|candidate| candidate.exists())
            })
            .unwrap_or_else(|| PathBuf::from("sharkshell-ui"))
    }
}

fn exec_shell(argv0: &str, args: &[String]) -> ! {
    let executable = shell_executable(argv0);
    let error = Command::new(&executable).args(args).exec();
    eprintln!(
        "sharkshell: failed to launch {}: {}",
        executable.display(),
        error
    );
    std::process::exit(1);
}

fn spawn_shell(argv0: &str, args: &[String]) -> Child {
    let executable = shell_executable(argv0);
    let mut command = Command::new(&executable);
    command.args(args);
    unsafe {
        command.pre_exec(|| {
            disable_hugepages();
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            eprintln!(
                "sharkshell: failed to launch {}: {}",
                executable.display(),
                error
            );
            std::process::exit(1);
        }
    }
}

fn disable_hugepages() {
    unsafe {
        libc::prctl(libc::PR_SET_THP_DISABLE, 1, 0, 0, 0);
    }
}

fn detach() {
    let first = unsafe { libc::fork() };
    if first < 0 {
        return;
    }
    if first > 0 {
        std::process::exit(0);
    }
    unsafe {
        libc::setsid();
    }
    let second = unsafe { libc::fork() };
    if second < 0 {
        return;
    }
    if second > 0 {
        std::process::exit(0);
    }
    if let Ok(file) = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/null")
    {
        use std::os::unix::io::AsRawFd;
        let fd = file.as_raw_fd();
        unsafe {
            libc::dup2(fd, 0);
            libc::dup2(fd, 1);
            libc::dup2(fd, 2);
        }
        std::mem::forget(file);
    }
}

fn launch_shell() -> ! {
    let argv0 = env::args().next().unwrap_or_else(|| "sharkshell".to_string());
    let args: Vec<String> = env::args().skip(1).collect();
    if is_client_command(&args) {
        exec_shell(&argv0, &args);
    }
    let mut detached = false;
    let args: Vec<String> = args
        .into_iter()
        .filter(|arg| {
            if arg == "-d" || arg == "--daemonize" {
                detached = true;
                false
            } else {
                true
            }
        })
        .collect();
    disable_hugepages();
    let envs: HashMap<String, String> = env::vars().collect();
    let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    let key = parse_key(&args, &cwd, &envs);
    let self_pid = std::process::id();
    let mut victims = Vec::new();
    if let Ok(entries) = fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let pid = match entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) {
                Some(pid) => pid,
                None => continue,
            };
            if pid == self_pid {
                continue;
            }
            if process_key(pid).as_ref() == Some(&key) {
                victims.push(pid);
            }
        }
    }
    for pid in &victims {
        unsafe {
            libc::kill(*pid as i32, libc::SIGTERM);
        }
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && victims.iter().any(|pid| process_alive(*pid)) {
        thread::sleep(Duration::from_millis(25));
    }
    for pid in &victims {
        if process_alive(*pid) {
            unsafe {
                libc::kill(*pid as i32, libc::SIGKILL);
            }
        }
    }
    if detached {
        detach();
    }
    let child = spawn_shell(&argv0, &args);
    serve(Some(child))
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args
        .first()
        .and_then(|arg| Path::new(arg).file_name())
        .and_then(|name| name.to_str())
        == Some("sharkshell")
    {
        launch_shell();
    }
    if args.get(1).map(String::as_str) == Some("spawn") {
        spawn_guard(&args);
    }

    serve(None)
}

fn serve(child: Option<Child>) -> ! {
    let (listener, clients, state) = match start_daemon() {
        Some(parts) => parts,
        None => {
            if let Some(mut child) = child {
                let _ = child.wait();
            }
            std::process::exit(1);
        }
    };

    {
        let clients = clients.clone();
        thread::spawn(move || niri_loop(clients));
    }
    {
        let clients = clients.clone();
        let state = state.clone();
        thread::spawn(move || desktop_loop(clients, state));
    }
    {
        let clients = clients.clone();
        let state = state.clone();
        thread::spawn(move || stats_loop(clients, state));
    }
    {
        let clients = clients.clone();
        let state = state.clone();
        thread::spawn(move || net_loop(clients, state));
    }
    {
        let clients = clients.clone();
        thread::spawn(move || input_loop(clients));
    }

    if let Some(mut child) = child {
        thread::spawn(move || {
            let code = child
                .wait()
                .ok()
                .and_then(|status| status.code())
                .unwrap_or(0);
            let _ = fs::remove_file(socket_path());
            std::process::exit(code);
        });
    }

    for stream in listener.incoming() {
        match stream {
            Ok(mut stream) => {
                let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                {
                    let state = state.lock().unwrap();
                    if let Some(message) = &state.desktop {
                        write_message(&mut stream, message);
                    }
                    if let Some(message) = &state.stats {
                        write_message(&mut stream, message);
                    }
                    if let Some(message) = &state.net {
                        write_message(&mut stream, message);
                    }
                }
                clients.lock().unwrap().push(stream);
                let clients = clients.clone();
                thread::spawn(move || refresh_snapshot(&clients));
            }
            Err(err) => {
                eprintln!("sharkshelld: accept failed: {}", err);
                thread::sleep(Duration::from_millis(200));
            }
        }
    }

    std::process::exit(0);
}

fn start_daemon() -> Option<(UnixListener, Clients, Arc<Mutex<SharedState>>)> {
    let clients: Clients = Arc::new(Mutex::new(Vec::new()));
    let state: Arc<Mutex<SharedState>> = Arc::new(Mutex::new(SharedState::default()));

    let socket = socket_path();
    if let Some(parent) = socket.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if socket.exists() {
        if UnixStream::connect(&socket).is_ok() {
            eprintln!("sharkshelld: already running at {}", socket.display());
            return None;
        }
        let _ = fs::remove_file(&socket);
    }

    let listener = match UnixListener::bind(&socket) {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("sharkshelld: failed to bind {}: {}", socket.display(), err);
            return None;
        }
    };
    let _ = fs::set_permissions(&socket, fs::Permissions::from_mode(0o600));
    Some((listener, clients, state))
}

fn spawn_guard(args: &[String]) -> ! {
    let mut index = 2;
    if args.get(index).map(String::as_str) == Some("--") {
        index += 1;
    }
    if index >= args.len() {
        eprintln!("sharkshelld: spawn requires a command");
        std::process::exit(2);
    }
    unsafe {
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
    }
    if unsafe { libc::getppid() } <= 1 {
        std::process::exit(1);
    }
    disable_hugepages();
    use std::os::unix::process::CommandExt;
    let error = Command::new(&args[index]).args(&args[index + 1..]).exec();
    eprintln!("sharkshelld: spawn failed: {}", error);
    std::process::exit(127);
}

fn socket_path() -> PathBuf {
    if let Ok(dir) = env::var("XDG_RUNTIME_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir).join("sharkshell.sock");
        }
    }
    let uid = unsafe { libc::getuid() };
    PathBuf::from(format!("/tmp/sharkshell-{}.sock", uid))
}

fn broadcast(clients: &Clients, msg: &Value) {
    let mut list = clients.lock().unwrap();
    if list.is_empty() {
        return;
    }
    let mut line = match serde_json::to_string(msg) {
        Ok(line) => line,
        Err(_) => return,
    };
    line.push('\n');
    list.retain_mut(|client| client.write_all(line.as_bytes()).is_ok());
}

fn write_message(stream: &mut UnixStream, msg: &Value) {
    let mut line = match serde_json::to_string(msg) {
        Ok(line) => line,
        Err(_) => return,
    };
    line.push('\n');
    let _ = stream.write_all(line.as_bytes());
}

fn niri_loop(clients: Clients) {
    loop {
        let _ = niri_session(&clients);
        broadcast(&clients, &json!({"type": "niri_status", "connected": false}));
        thread::sleep(Duration::from_secs(2));
    }
}

fn niri_socket() -> Option<PathBuf> {
    if let Ok(path) = env::var("NIRI_SOCKET") {
        if !path.is_empty() {
            return Some(PathBuf::from(path));
        }
    }
    let runtime = env::var("XDG_RUNTIME_DIR").ok()?;
    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in fs::read_dir(runtime).ok()?.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("niri.") || !name.ends_with(".sock") {
            continue;
        }
        let modified = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .unwrap_or(UNIX_EPOCH);
        if newest.as_ref().map_or(true, |(stamp, _)| modified > *stamp) {
            newest = Some((modified, entry.path()));
        }
    }
    newest.map(|(_, path)| path)
}

fn niri_session(clients: &Clients) -> io::Result<()> {
    let path = niri_socket()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "niri socket is not available"))?;
    let stream = UnixStream::connect(path)?;
    let mut writer = stream.try_clone()?;
    let mut reader = BufReader::new(stream);
    writer.write_all(b"\"EventStream\"\n")?;

    let mut line = String::new();
    reader.read_line(&mut line)?;
    if line.trim().is_empty() {
        return Ok(());
    }

    broadcast(clients, &json!({"type": "niri_status", "connected": true}));
    refresh_snapshot(clients);

    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(event) = serde_json::from_str::<Value>(trimmed) {
            broadcast(clients, &json!({"type": "niri", "event": event}));
        }
    }
}

fn refresh_snapshot(clients: &Clients) {
    if let Some(snapshot) = niri_snapshot() {
        broadcast(clients, &snapshot);
    }
}

fn niri_snapshot() -> Option<Value> {
    let path = niri_socket()?;
    let mut writer = UnixStream::connect(path).ok()?;
    writer.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let reader_stream = writer.try_clone().ok()?;
    let mut reader = BufReader::new(reader_stream);

    let workspaces = niri_request(&mut writer, &mut reader, "Workspaces")?
        .get("Ok")?
        .get("Workspaces")?
        .clone();
    let windows = niri_request(&mut writer, &mut reader, "Windows")?
        .get("Ok")?
        .get("Windows")?
        .clone();
    let layouts = niri_request(&mut writer, &mut reader, "KeyboardLayouts")?
        .get("Ok")?
        .get("KeyboardLayouts")?
        .clone();
    let overview = niri_request(&mut writer, &mut reader, "OverviewState")?
        .get("Ok")?
        .get("OverviewState")?
        .clone();

    Some(json!({
        "type": "snapshot",
        "workspaces": workspaces,
        "windows": windows,
        "keyboard_layouts": layouts,
        "overview": overview,
    }))
}

fn niri_request(
    writer: &mut UnixStream,
    reader: &mut BufReader<UnixStream>,
    request: &str,
) -> Option<Value> {
    writer
        .write_all(format!("\"{}\"\n", request).as_bytes())
        .ok()?;
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    serde_json::from_str::<Value>(&line).ok()
}

fn publish_desktop(
    clients: &Clients,
    state: &Arc<Mutex<SharedState>>,
    entries: Vec<Value>,
) {
    let message = json!({"type": "desktop", "entries": entries});
    state.lock().unwrap().desktop = Some(message.clone());
    broadcast(clients, &message);
}

fn desktop_loop(clients: Clients, state: Arc<Mutex<SharedState>>) {
    let dir = env::var("SHARKSHELL_DESKTOP_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| home().join("Plocha"));
    let cache = cache_dir().join("quickshell/desktop-icons");
    let _ = fs::create_dir_all(&cache);

    let inflight = Arc::new(Mutex::new(HashSet::new()));
    let failed = Arc::new(Mutex::new(HashSet::new()));
    let (tx, rx) = mpsc::channel::<Job>();
    let rx = Arc::new(Mutex::new(rx));
    let (pipe_read, pipe_write) = make_pipe();

    for _ in 0..2 {
        spawn_thumbnail_worker(
            rx.clone(),
            inflight.clone(),
            failed.clone(),
            pipe_write,
        );
    }

    loop {
        let inotify = match setup_inotify(&dir) {
            Some(fd) => fd,
            None => {
                thread::sleep(Duration::from_secs(2));
                continue;
            }
        };

        let entries = scan_desktop(&dir, &cache, &inflight, &failed, &tx);
        publish_desktop(&clients, &state, entries);

        loop {
            let mut fds = [
                libc::pollfd {
                    fd: inotify,
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: pipe_read,
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            let ready = unsafe { libc::poll(fds.as_mut_ptr(), 2, 30_000) };
            if ready == 0 {
                if !dir.exists() {
                    break;
                }
                continue;
            }
            if ready < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }

            let mut rescan = false;
            if fds[0].revents & libc::POLLIN != 0 {
                drain(inotify);
                rescan = true;
            }
            if fds[1].revents & libc::POLLIN != 0 {
                drain(pipe_read);
                rescan = true;
            }

            if !dir.exists() {
                break;
            }

            if rescan {
                thread::sleep(Duration::from_millis(250));
                let entries = scan_desktop(&dir, &cache, &inflight, &failed, &tx);
                publish_desktop(&clients, &state, entries);
            }
        }

        unsafe {
            libc::close(inotify);
        }
        thread::sleep(Duration::from_secs(2));
    }
}

fn home() -> PathBuf {
    env::var("HOME").map(PathBuf::from).unwrap_or_default()
}

fn cache_dir() -> PathBuf {
    env::var("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| home().join(".cache"))
}

fn make_pipe() -> (libc::c_int, libc::c_int) {
    let mut fds = [0; 2];
    unsafe {
        libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK);
    }
    (fds[0], fds[1])
}

fn drain(fd: libc::c_int) {
    let mut buf = [0u8; 512];
    loop {
        let n = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        if n <= 0 {
            break;
        }
    }
}

fn setup_inotify(dir: &Path) -> Option<libc::c_int> {
    let path = CString::new(dir.as_os_str().as_bytes()).ok()?;
    let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    let mask = libc::IN_CREATE
        | libc::IN_DELETE
        | libc::IN_MOVED_FROM
        | libc::IN_MOVED_TO
        | libc::IN_MODIFY
        | libc::IN_ATTRIB
        | libc::IN_CLOSE_WRITE;
    let watch = unsafe { libc::inotify_add_watch(fd, path.as_ptr(), mask) };
    if watch < 0 {
        unsafe {
            libc::close(fd);
        }
        return None;
    }
    Some(fd)
}

fn spawn_thumbnail_worker(
    rx: Arc<Mutex<mpsc::Receiver<Job>>>,
    inflight: Arc<Mutex<HashSet<String>>>,
    failed: Arc<Mutex<HashSet<String>>>,
    pipe: libc::c_int,
) {
    thread::spawn(move || loop {
        let job = {
            let guard = rx.lock().unwrap();
            guard.recv()
        };
        let job = match job {
            Ok(job) => job,
            Err(_) => break,
        };

        let ok = generate_thumbnail(&job);
        inflight.lock().unwrap().remove(&job.key);
        if !ok {
            failed.lock().unwrap().insert(job.key.clone());
        }
        unsafe {
            libc::write(pipe, b"x".as_ptr() as *const libc::c_void, 1);
        }
    });
}

fn generate_thumbnail(job: &Job) -> bool {
    let _ = fs::remove_file(&job.tmp);

    let mut ok = if job.kind == "image" {
        Command::new("magick")
            .arg(format!("{}[0]", job.path))
            .args([
                "-auto-orient",
                "-thumbnail",
                "192x192^",
                "-gravity",
                "center",
                "-extent",
                "192x192",
            ])
            .arg(&job.tmp)
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    } else {
        Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-ss", "1", "-i"])
            .arg(&job.path)
            .args([
                "-frames:v",
                "1",
                "-vf",
                "scale=192:192:force_original_aspect_ratio=increase,crop=192:192",
            ])
            .arg(&job.tmp)
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    };

    if !ok && job.kind != "image" {
        let _ = fs::remove_file(&job.tmp);
        ok = Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-i"])
            .arg(&job.path)
            .args([
                "-frames:v",
                "1",
                "-vf",
                "scale=192:192:force_original_aspect_ratio=increase,crop=192:192",
            ])
            .arg(&job.tmp)
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
    }

    if ok && fs::metadata(&job.tmp).map(|m| m.len() > 0).unwrap_or(false) {
        fs::rename(&job.tmp, &job.thumb).is_ok()
    } else {
        let _ = fs::remove_file(&job.tmp);
        false
    }
}

fn scan_desktop(
    dir: &Path,
    cache: &Path,
    inflight: &Arc<Mutex<HashSet<String>>>,
    failed: &Arc<Mutex<HashSet<String>>>,
    tx: &mpsc::Sender<Job>,
) -> Vec<Value> {
    let mut entries = Vec::new();
    let read_dir = match fs::read_dir(dir) {
        Ok(read_dir) => read_dir,
        Err(_) => return entries,
    };

    for entry in read_dir.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name.ends_with('~') {
            continue;
        }

        let path = entry.path();
        let meta = match fs::metadata(&path) {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        let is_dir = meta.is_dir();
        if !is_dir && !meta.is_file() {
            continue;
        }

        let size = meta.len();
        let mtime = meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs_f64())
            .unwrap_or(0.0);

        let (kind, mut display, mut icon, mut exec) = classify(&path, &name, is_dir);
        if kind == "desktop" {
            if let Some((desktop_name, desktop_icon, desktop_exec)) = read_desktop_file(&path) {
                if !desktop_name.is_empty() {
                    display = desktop_name;
                }
                icon = desktop_icon;
                exec = desktop_exec;
            }
        }

        let mut thumb = String::new();
        if kind == "image" || kind == "video" {
            let key = thumb_key(&path, mtime, size);
            let target = cache.join(format!("{}.jpg", key));
            if target.exists() {
                thumb = target.to_string_lossy().to_string();
            } else if !failed.lock().unwrap().contains(&key) {
                let mut set = inflight.lock().unwrap();
                if set.insert(key.clone()) {
                    let _ = tx.send(Job {
                        path: path.to_string_lossy().to_string(),
                        thumb: target.to_string_lossy().to_string(),
                        tmp: cache
                            .join(format!("{}.tmp.{}.jpg", key, std::process::id()))
                            .to_string_lossy()
                            .to_string(),
                        kind: kind.clone(),
                        key,
                    });
                }
            }
        }

        entries.push(json!({
            "is_dir": is_dir,
            "display": display,
            "path": path.to_string_lossy(),
            "thumb": thumb,
            "icon": icon,
            "kind": kind,
            "exec": exec,
        }));
    }

    entries
}

fn classify(path: &Path, name: &str, is_dir: bool) -> (String, String, String, String) {
    if is_dir {
        return ("folder".into(), name.into(), String::new(), String::new());
    }
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_lowercase();
    let kind = match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "avif" => "image",
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" => "video",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "opus" => "audio",
        "pdf" => "pdf",
        "zip" | "tar" | "tgz" | "gz" | "xz" | "zst" | "7z" | "rar" => "archive",
        "txt" | "md" | "log" | "conf" | "json" | "js" | "ts" | "py" | "sh" | "c" | "cpp"
        | "h" | "html" | "css" | "yml" | "yaml" | "toml" | "kdl" => "text",
        "desktop" => "desktop",
        _ => "file",
    };
    (kind.into(), name.into(), String::new(), String::new())
}

fn read_desktop_file(path: &Path) -> Option<(String, String, String)> {
    let text = fs::read_to_string(path).ok()?;
    let mut name = String::new();
    let mut icon = String::new();
    let mut exec = String::new();
    for line in text.lines() {
        if name.is_empty() {
            if let Some(value) = line.strip_prefix("Name=") {
                name = value.to_string();
            }
        }
        if icon.is_empty() {
            if let Some(value) = line.strip_prefix("Icon=") {
                icon = value.to_string();
            }
        }
        if exec.is_empty() {
            if let Some(value) = line.strip_prefix("Exec=") {
                exec = value.to_string();
            }
        }
    }
    Some((name, icon, exec))
}

fn thumb_key(path: &Path, mtime: f64, size: u64) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    let mut feed = |value: &str| {
        for byte in value.as_bytes() {
            hash ^= *byte as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
    };
    feed(&path.to_string_lossy());
    feed(&format!("|{:.6}|{}", mtime, size));
    format!("{:016x}", hash)
}

fn stats_loop(clients: Clients, state: Arc<Mutex<SharedState>>) {
    let mut previous: Option<(u64, u64)> = None;
    loop {
        let (total, idle) = read_cpu();
        let cpu = match previous {
            Some((prev_total, prev_idle)) => {
                let delta_total = total.saturating_sub(prev_total);
                let delta_idle = idle.saturating_sub(prev_idle);
                if delta_total > 0 {
                    ((1.0 - delta_idle as f64 / delta_total as f64) * 100.0).round() as i64
                } else {
                    -1
                }
            }
            None => -1,
        };
        previous = Some((total, idle));

        let (mem, mem_used, mem_total) = read_mem();
        let disk = read_disk();
        let gpu = read_gpu();
        let (backlight_available, backlight_device, backlight_value, backlight_max) =
            read_backlight();

        let message = json!({
            "type": "stats",
            "cpu": cpu,
            "mem": mem,
            "disk": disk,
            "gpu": gpu,
            "mem_used": mem_used,
            "mem_total": mem_total,
            "backlight_available": backlight_available,
            "backlight_device": backlight_device,
            "backlight_value": backlight_value,
            "backlight_max": backlight_max,
        });
        state.lock().unwrap().stats = Some(message.clone());
        broadcast(&clients, &message);

        thread::sleep(Duration::from_secs(2));
    }
}

fn net_loop(clients: Clients, state: Arc<Mutex<SharedState>>) {
    let mut previous: Option<(u64, u64)> = None;
    let mut last = String::new();
    let mut ssid = String::new();
    let mut cycle = 0u32;

    loop {
        let mut kind = "off";
        let mut wireless = false;
        let mut wifi: Option<String> = None;
        let mut iface = String::new();
        let mut eth = Vec::new();

        let mut radio = "enabled";
        if let Ok(entries) = fs::read_dir("/sys/class/rfkill") {
            for entry in entries.flatten() {
                let path = entry.path();
                if read_text(path.join("type")).trim() != "wlan" {
                    continue;
                }
                if read_text(path.join("soft")).trim() == "1"
                    || read_text(path.join("hard")).trim() == "1"
                {
                    radio = "disabled";
                }
            }
        }

        if let Ok(entries) = fs::read_dir("/sys/class/net") {
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                let oper = read_text(path.join("operstate"));
                let oper = oper.trim();
                if path.join("wireless").is_dir() {
                    wireless = true;
                    if oper == "up" {
                        wifi = Some(name.clone());
                        if kind != "eth" {
                            kind = "wifi";
                            iface = name;
                        }
                    }
                } else if path.join("device").exists() {
                    let carrier = read_text(path.join("carrier"));
                    let link_up = oper == "up" || carrier.trim() == "1";
                    let mut connection = if link_up { "disconnected" } else { "unavailable" };
                    if link_up {
                        if let Ok(index) = read_text(path.join("ifindex")).trim().parse::<u32>() {
                            let uuid = read_text(format!("/run/NetworkManager/devices/{}", index));
                            for line in uuid.lines() {
                                if let Some(value) = line.strip_prefix("connection-uuid=") {
                                    if !value.is_empty() {
                                        connection = "connected";
                                    }
                                }
                            }
                        }
                    }
                    if connection == "connected" {
                        kind = "eth";
                        iface = name.clone();
                    }
                    eth.push(json!({"name": name, "state": connection}));
                }
            }
        }

        let mut signal = 0i64;
        if let Some(name) = &wifi {
            let prefix = format!("{}:", name);
            for line in read_text("/proc/net/wireless").lines() {
                let mut fields = line.split_whitespace();
                if fields.next() != Some(prefix.as_str()) {
                    continue;
                }
                fields.next();
                let quality = fields
                    .next()
                    .unwrap_or("0")
                    .trim_end_matches('.')
                    .parse::<f64>()
                    .unwrap_or(0.0) as i64;
                let quality = quality.clamp(0, 100);
                signal = if quality <= 70 {
                    quality * 100 / 70
                } else {
                    quality
                };
                break;
            }
        }

        if wifi.is_none() {
            ssid.clear();
        } else if cycle == 0 || ssid.is_empty() {
            if let Some(name) = &wifi {
                if let Ok(output) = Command::new("nmcli")
                    .args(["-t", "-f", "GENERAL.CONNECTION", "device", "show", name])
                    .output()
                {
                    for line in String::from_utf8_lossy(&output.stdout).lines() {
                        if let Some(value) = line.strip_prefix("GENERAL.CONNECTION:") {
                            ssid = value.to_string();
                        }
                    }
                }
            }
        }
        cycle = (cycle + 1) % 5;

        let mut rx = 0u64;
        let mut tx = 0u64;
        if !iface.is_empty() {
            rx = read_text(format!("/sys/class/net/{}/statistics/rx_bytes", iface))
                .trim()
                .parse()
                .unwrap_or(0);
            tx = read_text(format!("/sys/class/net/{}/statistics/tx_bytes", iface))
                .trim()
                .parse()
                .unwrap_or(0);
        }
        let (down, up) = match previous {
            Some((previous_rx, previous_tx)) if rx >= previous_rx && tx >= previous_tx => {
                ((rx - previous_rx) / 2, (tx - previous_tx) / 2)
            }
            _ => (0, 0),
        };
        previous = Some((rx, tx));

        let message = json!({
            "type": "net",
            "kind": kind,
            "sig": signal,
            "ssid": ssid,
            "radio": radio,
            "wifi_present": wireless,
            "iface": iface,
            "down": down,
            "up": up,
            "eth": eth,
        });
        let key = message.to_string();
        if key != last {
            last = key;
            state.lock().unwrap().net = Some(message.clone());
            broadcast(&clients, &message);
        }

        thread::sleep(Duration::from_secs(2));
    }
}

struct InputDevice {
    fd: libc::c_int,
    axes: HashMap<u16, i32>,
}

fn input_loop(clients: Clients) {
    let mut devices: HashMap<PathBuf, InputDevice> = HashMap::new();
    let mut last_emit: Option<Instant> = None;

    loop {
        if let Ok(entries) = fs::read_dir("/dev/input") {
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if !name.starts_with("event") || devices.contains_key(&path) {
                    continue;
                }
                if let Some(device) = open_joystick(&path) {
                    devices.insert(path, device);
                }
            }
        }

        if devices.is_empty() {
            thread::sleep(Duration::from_secs(2));
            continue;
        }

        let paths: Vec<PathBuf> = devices.keys().cloned().collect();
        let mut fds: Vec<libc::pollfd> = paths
            .iter()
            .map(|path| libc::pollfd {
                fd: devices[path].fd,
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();

        let ready = unsafe {
            libc::poll(
                fds.as_mut_ptr(),
                fds.len() as libc::nfds_t,
                1000,
            )
        };
        if ready <= 0 {
            continue;
        }

        let mut dead = Vec::new();
        for index in 0..paths.len() {
            if fds[index].revents & libc::POLLIN == 0 {
                if fds[index].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                    dead.push(paths[index].clone());
                }
                continue;
            }

            let mut buf = [0u8; 24 * 64];
            let count = unsafe {
                let device = devices.get_mut(&paths[index]).unwrap();
                libc::read(
                    device.fd,
                    buf.as_mut_ptr() as *mut libc::c_void,
                    buf.len(),
                )
            };
            if count < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::WouldBlock {
                    continue;
                }
                dead.push(paths[index].clone());
                continue;
            }
            if count == 0 {
                continue;
            }

            let mut active = false;
            {
                let device = devices.get_mut(&paths[index]).unwrap();
                for chunk in buf[..count as usize].chunks_exact(24) {
                    let kind = u16::from_ne_bytes([chunk[16], chunk[17]]);
                    let code = u16::from_ne_bytes([chunk[18], chunk[19]]);
                    let value = i32::from_ne_bytes([chunk[20], chunk[21], chunk[22], chunk[23]]);
                    if kind == EV_KEY {
                        if value > 0 {
                            active = true;
                        }
                    } else if kind == EV_ABS {
                        if code == 16 || code == 17 {
                            if device.axes.get(&code).copied() != Some(value) {
                                device.axes.insert(code, value);
                                active = true;
                            }
                        } else if let Some(base) = device.axes.get(&code).copied() {
                            if (value - base).abs() >= 128 {
                                device.axes.insert(code, value);
                                active = true;
                            }
                        } else {
                            device.axes.insert(code, value);
                        }
                    }
                }
            }

            if active {
                let now = Instant::now();
                let allow = last_emit
                    .map(|stamp| now.duration_since(stamp) >= Duration::from_millis(200))
                    .unwrap_or(true);
                if allow {
                    last_emit = Some(now);
                    broadcast(&clients, &json!({"type": "activity"}));
                }
            }
        }

        for path in dead {
            if let Some(device) = devices.remove(&path) {
                unsafe {
                    libc::close(device.fd);
                }
            }
        }
    }
}

fn open_joystick(path: &Path) -> Option<InputDevice> {
    let name = CString::new(path.as_os_str().as_bytes()).ok()?;
    let fd = unsafe {
        libc::open(
            name.as_ptr(),
            libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return None;
    }

    let mut keys = [0u8; 96];
    let mut axes = [0u8; 96];
    let read_keys = unsafe {
        libc::ioctl(
            fd,
            eviocgbit(EV_KEY as u32, keys.len() as u32),
            keys.as_mut_ptr(),
        )
    } >= 0;
    let read_axes = unsafe {
        libc::ioctl(
            fd,
            eviocgbit(EV_ABS as u32, axes.len() as u32),
            axes.as_mut_ptr(),
        )
    } >= 0;
    let joystick = read_keys
        && (0x120..=0x13f).any(|code| bit_set(&keys, code))
        && (!read_axes || bit_set(&axes, 0) || bit_set(&axes, 1) || bit_set(&axes, 16) || bit_set(&axes, 17));

    if !joystick {
        unsafe {
            libc::close(fd);
        }
        return None;
    }

    Some(InputDevice {
        fd,
        axes: HashMap::new(),
    })
}

const EV_KEY: u16 = 0x01;
const EV_ABS: u16 = 0x03;

fn eviocgbit(event_type: u32, length: u32) -> libc::c_ulong {
    const READ: u32 = 2;
    ((READ << 30) | (length << 16) | ((b'E' as u32) << 8) | (0x20 + event_type)) as libc::c_ulong
}

fn bit_set(bits: &[u8], index: u32) -> bool {
    let byte = (index / 8) as usize;
    bits.get(byte)
        .map(|value| value & (1 << (index % 8)) != 0)
        .unwrap_or(false)
}

fn read_text(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

fn read_cpu() -> (u64, u64) {
    let text = fs::read_to_string("/proc/stat").unwrap_or_default();
    let line = text.lines().next().unwrap_or("");
    let mut fields = line.split_whitespace();
    fields.next();
    let values: Vec<u64> = fields.take(8).filter_map(|value| value.parse().ok()).collect();
    if values.len() < 5 {
        return (0, 0);
    }
    let idle = values.get(3).copied().unwrap_or(0) + values.get(4).copied().unwrap_or(0);
    let total = values.iter().sum();
    (total, idle)
}

fn read_mem() -> (i64, u64, u64) {
    let text = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let mut total = 0u64;
    let mut available = 0u64;
    let mut free = 0u64;
    let mut buffers = 0u64;
    let mut cached = 0u64;

    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let key = fields.next().unwrap_or("");
        let value = fields
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0);
        match key {
            "MemTotal:" => total = value,
            "MemAvailable:" => available = value,
            "MemFree:" => free = value,
            "Buffers:" => buffers = value,
            "Cached:" => cached = value,
            _ => {}
        }
    }

    if total == 0 {
        return (-1, 0, 0);
    }
    if available == 0 {
        available = free + buffers + cached;
    }
    let used = total.saturating_sub(available);
    (
        ((used as f64 / total as f64) * 100.0).round() as i64,
        used,
        total,
    )
}

fn read_disk() -> i64 {
    let path = match CString::new("/") {
        Ok(path) => path,
        Err(_) => return -1,
    };
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let result = unsafe { libc::statvfs(path.as_ptr(), &mut stat) };
    if result != 0 || stat.f_blocks == 0 {
        return -1;
    }
    let used = stat.f_blocks.saturating_sub(stat.f_bfree);
    let total = used.saturating_add(stat.f_bavail);
    if total == 0 {
        return -1;
    }
    ((used as f64 / total as f64) * 100.0).round() as i64
}

fn read_backlight() -> (bool, String, i64, i64) {
    let entries = match fs::read_dir("/sys/class/backlight") {
        Ok(entries) => entries,
        Err(_) => return (false, String::new(), -1, -1),
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let base = entry.path();
        let max = fs::read_to_string(base.join("max_brightness"))
            .ok()
            .and_then(|text| text.trim().parse::<i64>().ok())
            .unwrap_or(-1);
        let value = fs::read_to_string(base.join("brightness"))
            .ok()
            .and_then(|text| text.trim().parse::<i64>().ok())
            .unwrap_or(-1);
        return (true, name, value, max);
    }
    (false, String::new(), -1, -1)
}

fn read_gpu() -> i64 {
    let entries = match fs::read_dir("/sys/class/drm") {
        Ok(entries) => entries,
        Err(_) => return -1,
    };
    for entry in entries.flatten() {
        let path = entry.path().join("device/gpu_busy_percent");
        if let Ok(text) = fs::read_to_string(path) {
            if let Ok(value) = text.trim().parse::<i64>() {
                return value.clamp(0, 100);
            }
        }
    }
    -1
}
