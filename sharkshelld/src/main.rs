use std::collections::{HashMap, HashSet};
use std::env;
use std::ffi::CString;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::os::fd::{FromRawFd, OwnedFd};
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

use futures_util::StreamExt;
use serde_json::{json, Value};

mod apps;
mod artwork;
mod audio;
mod audio_watch;
mod avatar;
mod brightness;
mod bluetooth;
mod bar;
mod bus;
mod charge;
mod colors;
mod cover;
mod desktop_state;
mod dmabuf;
mod file_watch;
mod focus;
#[allow(dead_code)]
mod gamescope_clipboard;
mod gpu;
mod icons;
mod idle;
mod ipc;
mod keyboard_backlight;
mod look;
mod media;
mod mpris;
mod notifications;
mod perf;
mod settings;
mod settings_state;
mod ui_state;
mod vis_audio;
mod visualizer;
mod wallpaper;
mod wallpaper_media;
mod wallpaper_state;

pub type Clients = Arc<Mutex<Vec<UnixStream>>>;

#[derive(Default)]
pub struct SharedState {
    snapshots: HashMap<String, Value>,
}

#[derive(Clone)]
pub struct Ctx {
    pub clients: Clients,
    pub state: Arc<Mutex<SharedState>>,
    pub ui: Arc<Mutex<ui_state::UiState>>,
}

impl Ctx {
    pub fn broadcast(&self, msg: &Value) {
        broadcast(&self.clients, msg);
    }

    pub fn publish(&self, msg: Value) {
        if let Some(kind) = msg.get("type").and_then(Value::as_str) {
            if !matches!(kind, "activity" | "niri" | "niri_status" | "snapshot") {
                self.state
                    .lock()
                    .unwrap()
                    .snapshots
                    .insert(kind.to_string(), msg.clone());
            }
        }
        broadcast(&self.clients, &msg);
    }
}

#[derive(Clone)]
pub struct Routes {
    pub(crate) audio: mpsc::Sender<Value>,
    pub(crate) idle: mpsc::Sender<Value>,
    pub(crate) look: mpsc::Sender<Value>,
    pub(crate) net: mpsc::Sender<Value>,
    pub(crate) media: mpsc::Sender<Value>,
    pub(crate) apps: mpsc::Sender<Value>,
}

struct Job {
    key: String,
    path: String,
    thumb: String,
    tmp: String,
    kind: String,
}

const CLIENT_COMMANDS: [&str; 3] = ["ipc", "kill", "list"];

fn is_client_command(args: &[String]) -> bool {
    args.iter().any(|arg| {
        arg == "--help"
            || arg == "-h"
            || arg == "--version"
            || arg == "-V"
            || CLIENT_COMMANDS.contains(&arg.as_str())
    })
}

fn socket_path_for(runtime_dir: Option<&str>) -> PathBuf {
    if let Some(dir) = runtime_dir.filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir).join("sharkshell.sock");
    }
    let uid = unsafe { libc::getuid() };
    PathBuf::from(format!("/tmp/sharkshell-{}.sock", uid))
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

fn process_key(pid: u32) -> Option<PathBuf> {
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
    let envs = proc_envs(pid);
    Some(socket_path_for(envs.get("XDG_RUNTIME_DIR").map(String::as_str)))
}

fn process_alive(pid: u32) -> bool {
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

fn acquire_launch_lock() -> fs::File {
    let socket = socket_path();
    if let Some(parent) = socket.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let path = socket.with_extension("lock");
    let file = fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(&path)
        .unwrap_or_else(|error| {
            eprintln!(
                "sharkshell: failed to open lock {}: {}",
                path.display(),
                error
            );
            std::process::exit(1);
        });
    use std::os::unix::io::AsRawFd;
    loop {
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } == 0 {
            return file;
        }
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        eprintln!(
            "sharkshell: failed to lock {}: {}",
            path.display(),
            error
        );
        std::process::exit(1);
    }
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
        match args.first().map(String::as_str) {
            Some("ipc") => client_ipc(&args),
            Some("kill") => client_kill(),
            Some("list") => client_list(),
            _ => exec_shell(&argv0, &args),
        }
    }
    let reload_args = args.clone();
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
    let lock = acquire_launch_lock();
    let key = socket_path();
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
            if process_key(pid).as_deref() == Some(key.as_path()) {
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
    prepare_runtime();
    let (listener, clients, state) = match start_daemon() {
        Some(parts) => parts,
        None => std::process::exit(1),
    };
    if detached {
        detach();
        if let Some(root) = reload_source_root() {
            reload_start(root, reload_args);
        }
    }
    let child = spawn_shell(&argv0, &args);
    drop(lock);
    serve_daemon(listener, clients, state, Some(child))
}

fn daemon_request(message: Value) -> Result<Value, String> {
    let mut stream = UnixStream::connect(socket_path())
        .map_err(|error| format!("failed to connect to sharkshelld: {error}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|error| format!("failed to configure ipc read timeout: {error}"))?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(|error| format!("failed to configure ipc write timeout: {error}"))?;
    let mut line = serde_json::to_string(&message)
        .map_err(|error| format!("failed to encode ipc request: {error}"))?;
    line.push('\n');
    stream
        .write_all(line.as_bytes())
        .map_err(|error| format!("failed to send ipc request: {error}"))?;
    let mut reader = BufReader::new(stream);
    let mut response = String::new();
    loop {
        response.clear();
        let read = reader
            .read_line(&mut response)
            .map_err(|error| format!("failed to read ipc response: {error}"))?;
        if read == 0 {
            return Err("sharkshelld closed the connection before replying".to_string());
        }
        let Ok(message) = serde_json::from_str::<Value>(&response) else {
            continue;
        };
        if message.get("type").and_then(Value::as_str) == Some("ipc_reply") {
            return ipc::IpcReply::from_json(&message);
        }
    }
}

fn print_ipc_value(value: &Value) {
    match value {
        Value::Null => {}
        Value::String(text) => println!("{text}"),
        other => println!("{other}"),
    }
}

fn client_ipc(args: &[String]) -> ! {
    if args.get(1).map(String::as_str) == Some("list") {
        print!("{}", ipc::list_text());
        std::process::exit(0);
    }
    let request = match ipc::IpcRequest::from_cli(args) {
        Ok(request) => request,
        Err(error) => {
            eprintln!("sharkshell: {error}");
            std::process::exit(2);
        }
    };
    match daemon_request(request.to_message()) {
        Ok(value) => {
            print_ipc_value(&value);
            std::process::exit(0);
        }
        Err(error) => {
            eprintln!("sharkshell: {error}");
            std::process::exit(1);
        }
    }
}

fn client_kill() -> ! {
    match daemon_request(json!({"op": "daemon.kill"})) {
        Ok(_) => std::process::exit(0),
        Err(error) => {
            eprintln!("sharkshell: {error}");
            std::process::exit(1);
        }
    }
}

fn client_list() -> ! {
    print!("{}", ipc::list_text());
    std::process::exit(0);
}

fn prepare_runtime() {
    settings::migrate_legacy();
    let _ = fs::create_dir_all(settings::settings_dir());
    let _ = fs::create_dir_all(cache_dir().join("sharkshell"));
}

fn reload_source_root() -> Option<PathBuf> {
    if let Some(dir) = env::var_os("SHARKSHELL_SOURCE_DIR") {
        let path = PathBuf::from(dir);
        if path.join("sharkshelld/Cargo.toml").is_file() {
            return Some(fs::canonicalize(&path).unwrap_or(path));
        }
    }
    let mut dir = env::current_dir().ok()?;
    loop {
        if dir.join("sharkshelld/Cargo.toml").is_file() && dir.join("flake.nix").is_file() {
            return Some(dir);
        }
        if !dir.pop() {
            return None;
        }
    }
}

fn reload_start(root: PathBuf, args: Vec<String>) {
    thread::spawn(move || reload_loop(root, args));
}

fn reload_loop(root: PathBuf, args: Vec<String>) {
    loop {
        let Some(fd) = reload_setup_watch(&root) else {
            thread::sleep(Duration::from_secs(1));
            continue;
        };
        let raw = {
            use std::os::fd::AsRawFd;
            fd.as_raw_fd()
        };
        loop {
            if !reload_wait_events(raw, -1) {
                break;
            }
            reload_debounce(raw);
            reload_add_tree(raw, &root.join("sharkshelld/src"));
            let Some(executable) = reload_build(&root) else {
                continue;
            };
            if reload_wait_events(raw, 0) {
                continue;
            }
            match Command::new(&executable).args(&args).spawn() {
                Ok(_) => {}
                Err(error) => reload_record(&format!(
                    "sharkshell: reload failed to launch {}: {}\n",
                    executable.display(),
                    error
                )),
            }
        }
    }
}

fn reload_setup_watch(root: &Path) -> Option<OwnedFd> {
    let base = root.join("sharkshelld");
    let src = base.join("src");
    if !src.is_dir() {
        return None;
    }
    let raw = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    if raw < 0 {
        return None;
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    reload_add_watch(raw, &base);
    reload_add_tree(raw, &src);
    Some(fd)
}

fn reload_add_tree(fd: libc::c_int, dir: &Path) {
    reload_add_watch(fd, dir);
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            reload_add_tree(fd, &entry.path());
        }
    }
}

fn reload_add_watch(fd: libc::c_int, path: &Path) {
    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
        return;
    };
    let mask = libc::IN_CREATE
        | libc::IN_DELETE
        | libc::IN_MOVED_FROM
        | libc::IN_MOVED_TO
        | libc::IN_MODIFY
        | libc::IN_CLOSE_WRITE
        | libc::IN_ATTRIB;
    unsafe {
        libc::inotify_add_watch(fd, path.as_ptr(), mask);
    }
}

fn reload_wait_events(fd: libc::c_int, timeout: libc::c_int) -> bool {
    let mut poll = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    loop {
        let ready = unsafe { libc::poll(&mut poll, 1, timeout) };
        if ready > 0 {
            return poll.revents & libc::POLLIN != 0;
        }
        if ready == 0 {
            return false;
        }
        if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return false;
        }
    }
}

fn reload_debounce(fd: libc::c_int) {
    loop {
        drain(fd);
        if !reload_wait_events(fd, 120) {
            return;
        }
    }
}

fn reload_build(root: &Path) -> Option<PathBuf> {
    let log_path = cache_dir().join("sharkshell/reload.log");
    let output = match Command::new("nix")
        .args([
            "build",
            ".#sharkshell",
            "--no-link",
            "--print-out-paths",
            "--print-build-logs",
        ])
        .current_dir(root)
        .output()
    {
        Ok(output) => output,
        Err(error) => {
            reload_record(&format!("sharkshell: reload build failed: {}\n", error));
            return None;
        }
    };
    let mut log = output.stdout.clone();
    log.extend_from_slice(&output.stderr);
    let _ = fs::write(&log_path, log);
    if !output.status.success() {
        return None;
    }
    let dir = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .rev()
        .find(|line| line.starts_with("/nix/store/"))
        .map(PathBuf::from)?;
    let executable = dir.join("bin/sharkshell");
    executable.exists().then_some(executable)
}

fn reload_record(message: &str) {
    let dir = cache_dir().join("sharkshell");
    let _ = fs::create_dir_all(&dir);
    if let Ok(mut file) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("reload.log"))
    {
        let _ = file.write_all(message.as_bytes());
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.get(1).map(String::as_str) == Some("probe-renderer") {
        println!("{}", gpu::probe_backend().as_str());
        return;
    }
    if args.get(1).map(String::as_str) == Some("spawn-detached") {
        spawn_detached_guard(&args);
    }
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

    serve()
}

fn hold_inhibitor(what: &'static str, reason: &'static str) -> Option<OwnedFd> {
    zbus::block_on(async {
        let connection = zbus::Connection::system().await.ok()?;
        let reply = connection
            .call_method(
                Some("org.freedesktop.login1"),
                "/org/freedesktop/login1",
                Some("org.freedesktop.login1.Manager"),
                "Inhibit",
                &(what, "sharkshell", reason, "block"),
            )
            .await
            .ok()?;
        let fd: zbus::OwnedFd = reply.body().deserialize().ok()?;
        Some(OwnedFd::from(fd))
    })
}

fn hold_power_key_inhibitor() -> Option<OwnedFd> {
    hold_inhibitor(
        "handle-power-key",
        "Power key handling is owned by sharkshell",
    )
}

fn hold_lid_switch_inhibitor() -> Option<OwnedFd> {
    hold_inhibitor(
        "handle-lid-switch",
        "Lid switch handling is owned by sharkshell",
    )
}

fn serve() -> ! {
    prepare_runtime();
    let (listener, clients, state) = match start_daemon() {
        Some(parts) => parts,
        None => std::process::exit(1),
    };
    serve_daemon(listener, clients, state, None)
}

fn serve_daemon(
    listener: UnixListener,
    clients: Clients,
    state: Arc<Mutex<SharedState>>,
    child: Option<Child>,
) -> ! {
    let ctx = Ctx {
        clients: clients.clone(),
        state: state.clone(),
        ui: Arc::new(Mutex::new(ui_state::UiState::default())),
    };
    ui_state::publish_initial(&ctx);
    let _ = keyboard_backlight::restore_saved();
    let (keyboard_available, keyboard_bright) = keyboard_backlight::status();
    ctx.publish(json!({
        "type": "keyboard_brightness",
        "available": keyboard_available,
        "bright": keyboard_bright
    }));
    thread::spawn(keyboard_backlight::monitor);

    thread::spawn(|| {
        let _inhibitor = hold_power_key_inhibitor();
        loop {
            thread::park();
        }
    });
    thread::spawn(bar::run);
    thread::spawn(wallpaper::run);
    {
        let ctx = ctx.clone();
        thread::spawn(move || wallpaper_state::run(ctx));
    }
    {
        let ctx = ctx.clone();
        thread::spawn(move || desktop_state::run(ctx));
    }
    {
        let ctx = ctx.clone();
        thread::spawn(move || avatar::run(ctx));
    }
    {
        let ctx = ctx.clone();
        thread::spawn(move || settings_state::run(ctx));
    }
    {
        let ctx = ctx.clone();
        thread::spawn(move || perf::run(ctx));
    }
    thread::spawn(charge::monitor);
    {
        let ctx = ctx.clone();
        thread::spawn(move || visualizer::run(ctx));
    }
    {
        let ctx = ctx.clone();
        thread::spawn(move || mpris::run(ctx));
    }
    {
        let ctx = ctx.clone();
        thread::spawn(move || notifications::run(ctx));
    }
    {
        let ctx = ctx.clone();
        thread::spawn(move || bluetooth::run(ctx));
    }

    let (audio_tx, audio_rx) = mpsc::channel::<Value>();
    {
        let signal_rx = audio_watch::spawn_volume_watch();
        let wake_tx = audio_tx.clone();
        thread::spawn(move || {
            while signal_rx.recv().is_ok() {
                if wake_tx.send(json!({"op": "audio.wake"})).is_err() {
                    break;
                }
            }
        });
    }
    let (idle_tx, idle_rx) = mpsc::channel::<Value>();
    let (look_tx, look_rx) = mpsc::channel::<Value>();
    let (net_tx, net_rx) = mpsc::channel::<Value>();
    let (media_tx, media_rx) = mpsc::channel::<Value>();
    let (apps_tx, apps_rx) = mpsc::channel::<Value>();
    let apps_wake = apps_tx.clone();
    let routes = Routes {
        audio: audio_tx,
        idle: idle_tx.clone(),
        look: look_tx,
        net: net_tx,
        media: media_tx,
        apps: apps_tx,
    };

    {
        let ctx = ctx.clone();
        thread::spawn(move || niri_loop(ctx));
    }
    {
        let ctx = ctx.clone();
        thread::spawn(move || desktop_loop(ctx));
    }
    {
        let ctx = ctx.clone();
        thread::spawn(move || stats_loop(ctx));
    }
    {
        let ctx = ctx.clone();
        thread::spawn(move || net_loop(ctx, net_rx));
    }
    {
        let idle_tx = idle_tx.clone();
        thread::spawn(move || input_loop(idle_tx));
    }
    {
        let idle_tx = idle_tx.clone();
        thread::spawn(move || lid_loop(idle_tx));
    }
    {
        let ctx = ctx.clone();
        thread::spawn(move || idle::run(ctx, idle_rx, idle_tx));
    }
    {
        let ctx = ctx.clone();
        thread::spawn(move || audio::run(ctx, audio_rx));
    }
    {
        let ctx = ctx.clone();
        thread::spawn(move || look::run(ctx, look_rx));
    }
    {
        let ctx = ctx.clone();
        thread::spawn(move || media::run(ctx, media_rx));
    }
    {
        let ctx = ctx.clone();
        thread::spawn(move || apps::run(ctx, apps_rx, apps_wake));
    }
    thread::spawn(gamescope_clipboard::watch_gamescope);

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
                    let mut messages: Vec<&Value> = state.snapshots.values().collect();
                    messages.sort_by_key(|msg| {
                        msg.get("type")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string()
                    });
                    for message in messages {
                        write_message(&mut stream, message);
                    }
                }
                let reply_stream = stream.try_clone().ok();
                if let Ok(reader_stream) = stream.try_clone() {
                    let ctx = ctx.clone();
                    let routes = routes.clone();
                    thread::spawn(move || {
                        let mut writer = reply_stream;
                        let mut reader = BufReader::new(reader_stream);
                        let mut line = String::new();
                        loop {
                            line.clear();
                            match reader.read_line(&mut line) {
                                Ok(0) | Err(_) => break,
                                Ok(_) => {
                                    if let Ok(message) = serde_json::from_str::<Value>(&line) {
                                        handle_socket_message(
                                            &ctx,
                                            &routes,
                                            message,
                                            writer.as_mut(),
                                        );
                                    }
                                }
                            }
                        }
                    });
                }
                clients.lock().unwrap().push(stream);
                let ctx = ctx.clone();
                thread::spawn(move || refresh_snapshot(&ctx));
            }
            Err(err) => {
                eprintln!("sharkshelld: accept failed: {}", err);
                thread::sleep(Duration::from_millis(200));
            }
        }
    }

    std::process::exit(0);
}

fn route(routes: &Routes, op: &str) -> Option<mpsc::Sender<Value>> {
    if op.starts_with("idle.") {
        return Some(routes.idle.clone());
    }
    if op.starts_with("look.")
        || op.starts_with("theme.")
        || op.starts_with("transparency.")
        || op.starts_with("blur.")
        || op.starts_with("corner.")
        || op.starts_with("rgb.")
        || op.starts_with("apptheme.")
    {
        return Some(routes.look.clone());
    }
    if op.starts_with("net.") {
        return Some(routes.net.clone());
    }
    if op.starts_with("clipboard.") || op.starts_with("wallpaper.") {
        return Some(routes.media.clone());
    }
    if op.starts_with("apps.") || op.starts_with("launcher.") {
        return Some(routes.apps.clone());
    }
    None
}

fn handle_socket_message(
    ctx: &Ctx,
    routes: &Routes,
    message: Value,
    writer: Option<&mut UnixStream>,
) {
    match message.get("op").and_then(Value::as_str).unwrap_or("") {
        "ipc.call" => {
            let reply = match ipc::IpcRequest::from_message(&message) {
                Ok(request) => ipc::dispatch(ctx, routes, &request),
                Err(error) => ipc::IpcReply::error(error),
            };
            if let Some(stream) = writer {
                let _guard = ctx.clients.lock().unwrap();
                write_message(stream, &reply.to_json());
            }
            return;
        }
        "daemon.kill" => {
            if let Some(stream) = writer {
                let _guard = ctx.clients.lock().unwrap();
                write_message(stream, &ipc::IpcReply::ok().to_json());
            }
            thread::spawn(|| {
                thread::sleep(Duration::from_millis(100));
                let _ = fs::remove_file(socket_path());
                std::process::exit(0);
            });
            return;
        }
        _ => {}
    }
    handle_command(ctx, routes, message);
}

pub(crate) fn handle_command(ctx: &Ctx, routes: &Routes, message: Value) {
    let op = message
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if op.is_empty() {
        return;
    }
    if op == "ipc.command" {
        let target = message
            .get("target")
            .and_then(Value::as_str)
            .unwrap_or("");
        let action = message
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or("");
        let args = message.get("args").cloned().unwrap_or_else(|| json!([]));
        ctx.broadcast(&json!({
            "type": "ipc",
            "target": target,
            "action": action,
            "args": args,
        }));
        return;
    }
    if settings_state::handle(ctx, &message) {
        return;
    }
    if perf::handle(ctx, &message) {
        return;
    }
    if visualizer::handle(ctx, &message) {
        return;
    }
    if audio::route(&routes.audio, &message) {
        return;
    }
    if mpris::handle(ctx, &message) {
        return;
    }
    if notifications::handle(ctx, &message) {
        return;
    }
    if bluetooth::handle(ctx, &message) {
        return;
    }
    if op == "ui.lock" {
        let before = ctx.ui.lock().unwrap().is_locked();
        if ui_state::handle(ctx, &message) {
            let after = ctx.ui.lock().unwrap().is_locked();
            if before != after {
                let _ = routes.idle.send(json!({"op": "idle.locked", "locked": after}));
            }
            return;
        }
    }
    if ui_state::handle(ctx, &message) {
        return;
    }
    match op.as_str() {
        "ui.notif" => {
            let count = message
                .get("meaningful_count")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            ctx.publish(json!({"type": "bar_notif", "meaningful_count": count}));
            return;
        }
        "focus" | "focus.app" | "apps.focus" => {
            let pid = message.get("pid").and_then(Value::as_i64).unwrap_or(-1);
            let app = message
                .get("app")
                .or_else(|| message.get("desktopEntry"))
                .or_else(|| message.get("appName"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            thread::spawn(move || focus::focus_pid(pid, &app));
            return;
        }
        _ => {}
    }
    if avatar::handle(ctx, &message) {
        return;
    }
    if op == "brightness.set" {
        let value = message
            .get("value")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        let (available, _, _, max) = read_backlight();
        let published = if available && max > 0 {
            let target = ((max as f64 * value).round() as i64).clamp(0, max);
            target as f64 / max as f64
        } else {
            value
        };
        brightness::set(value);
        if available {
            ctx.publish(json!({
                "type": "brightness",
                "available": true,
                "bright": published
            }));
        }
        return;
    }
    if op == "keyboard_brightness.set" {
        let value = message
            .get("value")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        if let Some(published) = keyboard_backlight::set(value) {
            ctx.publish(json!({
                "type": "keyboard_brightness",
                "available": true,
                "bright": published
            }));
        }
        return;
    }
    if op == "keyboard_brightness.step" {
        let delta = message.get("delta").and_then(Value::as_i64).unwrap_or(0);
        if let Some(published) = keyboard_backlight::step(delta) {
            ctx.publish(json!({
                "type": "keyboard_brightness",
                "available": true,
                "bright": published
            }));
        }
        return;
    }
    if wallpaper_state::handle(ctx, &message) {
        if op == "wallpaper.set" {
            if let Some(path) = message.get("path").and_then(Value::as_str) {
                let _ = routes.look.send(json!({"op": "look.wallpaper", "path": path}));
            }
        }
        return;
    }
    if desktop_state::handle(ctx, &message) {
        return;
    }
    if let Some(sender) = route(routes, &op) {
        let _ = sender.send(message);
        return;
    }
    ctx.broadcast(&json!({"type": "error", "op": op}));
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

fn spawn_detached_guard(args: &[String]) -> ! {
    let mut index = 2;
    if args.get(index).map(String::as_str) == Some("--") {
        index += 1;
    }
    if index >= args.len() {
        eprintln!("sharkshelld: spawn-detached requires a command");
        std::process::exit(2);
    }
    let mut fds = [0i32; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        std::process::exit(1);
    }
    let first = unsafe { libc::fork() };
    if first < 0 {
        std::process::exit(1);
    }
    if first > 0 {
        unsafe {
            libc::close(fds[1]);
        }
        let mut status = 0;
        unsafe {
            libc::waitpid(first, &mut status, 0);
        }
        let mut buf = [0u8; 4];
        let read = unsafe {
            libc::read(
                fds[0],
                buf.as_mut_ptr() as *mut libc::c_void,
                buf.len(),
            )
        };
        let ok = read == 0
            && libc::WIFEXITED(status)
            && libc::WEXITSTATUS(status) == 0;
        unsafe {
            libc::close(fds[0]);
        }
        std::process::exit(if ok { 0 } else { 1 });
    }
    unsafe {
        libc::close(fds[0]);
    }
    if unsafe { libc::setsid() } < 0 {
        unsafe {
            libc::_exit(1);
        }
    }
    let second = unsafe { libc::fork() };
    if second < 0 {
        unsafe {
            libc::_exit(1);
        }
    }
    if second > 0 {
        unsafe {
            libc::_exit(0);
        }
    }
    let error = Command::new(&args[index]).args(&args[index + 1..]).exec();
    let code = error.raw_os_error().unwrap_or(1);
    unsafe {
        let bytes = code.to_ne_bytes();
        libc::write(fds[1], bytes.as_ptr() as *const libc::c_void, bytes.len());
        libc::close(fds[1]);
        libc::_exit(127);
    }
}

fn socket_path() -> PathBuf {
    let dir = env::var("XDG_RUNTIME_DIR").ok();
    socket_path_for(dir.as_deref())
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

fn niri_loop(ctx: Ctx) {
    loop {
        let _ = niri_session(&ctx);
        ui_state::set_overview(&ctx, false);
        ctx.broadcast(&json!({"type": "niri_status", "connected": false}));
        thread::sleep(Duration::from_secs(2));
    }
}

pub fn niri_socket() -> Option<PathBuf> {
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

fn niri_session(ctx: &Ctx) -> io::Result<()> {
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

    ctx.broadcast(&json!({"type": "niri_status", "connected": true}));
    refresh_snapshot(ctx);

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
            if let Some(open) = event
                .get("OverviewOpenedOrClosed")
                .and_then(|value| value.get("is_open"))
                .and_then(Value::as_bool)
            {
                ui_state::set_overview(ctx, open);
            }
            ctx.broadcast(&json!({"type": "niri", "event": event}));
        }
    }
}

fn refresh_snapshot(ctx: &Ctx) {
    if let Some(snapshot) = niri_snapshot() {
        if let Some(open) = snapshot
            .get("overview")
            .and_then(|value| value.get("is_open"))
            .and_then(Value::as_bool)
        {
            ui_state::set_overview(ctx, open);
        }
        ctx.broadcast(&snapshot);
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

fn publish_desktop(ctx: &Ctx, entries: Vec<Value>) {
    ctx.publish(json!({"type": "desktop", "entries": entries}));
}

fn desktop_loop(ctx: Ctx) {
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
        publish_desktop(&ctx, entries);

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
                publish_desktop(&ctx, entries);
            }
        }

        unsafe {
            libc::close(inotify);
        }
        thread::sleep(Duration::from_secs(2));
    }
}

pub fn home() -> PathBuf {
    env::var("HOME").map(PathBuf::from).unwrap_or_default()
}

pub fn cache_dir() -> PathBuf {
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

fn stats_loop(ctx: Ctx) {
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
        let backlight_bright = if backlight_max > 0 && backlight_value >= 0 {
            (backlight_value as f64 / backlight_max as f64).clamp(0.0, 1.0)
        } else {
            -1.0
        };
        let (keyboard_available, keyboard_bright) = keyboard_backlight::status();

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
            "backlight_bright": backlight_bright,
            "keyboard_backlight_available": keyboard_available,
            "keyboard_backlight_bright": keyboard_bright,
        });
        ctx.publish(message);

        thread::sleep(Duration::from_secs(2));
    }
}

fn nmcli(args: &[&str]) -> (bool, String) {
    match Command::new("nmcli").args(args).output() {
        Ok(output) => {
            let mut text = String::from_utf8_lossy(&output.stdout).to_string();
            let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if !err.is_empty() {
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push_str(&err);
            }
            (output.status.success(), text)
        }
        Err(err) => (false, err.to_string()),
    }
}

fn parse_wifi_networks(text: &str) -> Vec<Value> {
    let mut seen: HashMap<String, (i64, bool, bool)> = HashMap::new();
    let mut order = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split(':').collect();
        if parts.len() < 3 {
            continue;
        }
        let in_use = parts[0] == "*";
        let signal = parts[1].parse::<i64>().unwrap_or(0);
        let secure = !parts[2].trim().is_empty();
        let name = parts[3..].join(":");
        if name.is_empty() {
            continue;
        }
        if let Some(entry) = seen.get_mut(&name) {
            if signal > entry.0 {
                entry.0 = signal;
            }
            entry.1 = entry.1 || secure;
            entry.2 = entry.2 || in_use;
        } else {
            order.push(name.clone());
            seen.insert(name, (signal, secure, in_use));
        }
    }
    let mut list: Vec<Value> = order
        .into_iter()
        .filter_map(|name| {
            let (sig, secure, active) = seen.get(&name)?;
            Some(json!({
                "ssid": name,
                "sig": sig,
                "secure": secure,
                "active": active,
            }))
        })
        .collect();
    list.sort_by(|a, b| {
        let aa = a.get("active").and_then(Value::as_bool).unwrap_or(false);
        let ba = b.get("active").and_then(Value::as_bool).unwrap_or(false);
        let asig = a.get("sig").and_then(Value::as_i64).unwrap_or(0);
        let bsig = b.get("sig").and_then(Value::as_i64).unwrap_or(0);
        ba.cmp(&aa).then(bsig.cmp(&asig))
    });
    list
}

fn parse_known_ssids(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_suffix(":802-11-wireless") {
            out.push(rest.replace("\\:", ":"));
        }
    }
    out
}

fn read_net_sysfs() -> Value {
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

    json!({
        "kind": kind,
        "sig": signal,
        "radio": radio,
        "wifi_present": wireless,
        "iface": iface,
        "wifi": wifi,
        "eth": eth,
    })
}

struct NetState {
    previous: Option<(u64, u64)>,
    last: Option<Value>,
    ssid: String,
    active_ssid: String,
    networks: Vec<Value>,
    known_ssids: Vec<String>,
    scanning: bool,
    connecting: String,
    last_error: String,
    failed_ssid: String,
    wifi_pending: String,
    eth_pending: HashMap<String, bool>,
    cycle: u32,
    sysfs: Value,
}

fn net_refresh(st: &mut NetState) {
    st.sysfs = read_net_sysfs();
    if let Some(wifi) = st.sysfs.get("wifi").and_then(Value::as_str) {
        if st.cycle == 0 || st.ssid.is_empty() {
            let (ok, output) = nmcli(&["-t", "-f", "GENERAL.CONNECTION", "device", "show", wifi]);
            if ok {
                for line in output.lines() {
                    if let Some(value) = line.strip_prefix("GENERAL.CONNECTION:") {
                        if value != "--" {
                            st.ssid = value.to_string();
                        }
                    }
                }
            }
        }
    } else {
        st.ssid.clear();
    }
    if !st.active_ssid.is_empty() && st.active_ssid == st.ssid {
        st.active_ssid = st.ssid.clone();
    }
    st.cycle = (st.cycle + 1) % 5;
    let eth = st
        .sysfs
        .get("eth")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut remove = Vec::new();
    for (device, on) in st.eth_pending.iter() {
        let state = eth
            .iter()
            .find(|item| item.get("name").and_then(Value::as_str) == Some(device.as_str()))
            .and_then(|item| item.get("state").and_then(Value::as_str))
            .unwrap_or("");
        let done = if *on {
            state.starts_with("connected")
        } else {
            state == "disconnected" || state == "unavailable" || state == "unmanaged"
        };
        if done {
            remove.push(device.clone());
        }
    }
    for device in remove {
        st.eth_pending.remove(&device);
    }
}

fn net_publish(ctx: &Ctx, st: &mut NetState) {
    let iface = st.sysfs.get("iface").and_then(Value::as_str).unwrap_or("");
    let mut rx_bytes = 0u64;
    let mut tx_bytes = 0u64;
    if !iface.is_empty() {
        rx_bytes = read_text(format!("/sys/class/net/{}/statistics/rx_bytes", iface))
            .trim()
            .parse()
            .unwrap_or(0);
        tx_bytes = read_text(format!("/sys/class/net/{}/statistics/tx_bytes", iface))
            .trim()
            .parse()
            .unwrap_or(0);
    }
    let (down, up) = match st.previous {
        Some((previous_rx, previous_tx))
            if rx_bytes >= previous_rx && tx_bytes >= previous_tx =>
        {
            ((rx_bytes - previous_rx) / 2, (tx_bytes - previous_tx) / 2)
        }
        _ => (0, 0),
    };
    st.previous = Some((rx_bytes, tx_bytes));

    let message = json!({
        "type": "net",
        "kind": st.sysfs.get("kind").cloned().unwrap_or(json!("off")),
        "sig": st.sysfs.get("sig").cloned().unwrap_or(json!(0)),
        "ssid": st.ssid,
        "active_ssid": st.active_ssid,
        "radio": st.sysfs.get("radio").cloned().unwrap_or(json!("enabled")),
        "wifi_present": st.sysfs.get("wifi_present").cloned().unwrap_or(json!(false)),
        "iface": iface,
        "down": down,
        "up": up,
        "eth": st.sysfs.get("eth").cloned().unwrap_or(json!([])),
        "networks": st.networks,
        "known_ssids": st.known_ssids,
        "scanning": st.scanning,
        "connecting": st.connecting,
        "last_error": st.last_error,
        "failed_ssid": st.failed_ssid,
        "wifi_pending": st.wifi_pending,
        "eth_pending": st.eth_pending,
    });
    if st.last.as_ref() != Some(&message) {
        st.last = Some(message.clone());
        ctx.publish(message);
    }
}

fn net_scan(st: &mut NetState) {
    st.scanning = true;
    let radio = st
        .sysfs
        .get("radio")
        .and_then(Value::as_str)
        .unwrap_or("enabled");
    let present = st
        .sysfs
        .get("wifi_present")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if present && radio == "enabled" {
        let (ok_list, output) = nmcli(&[
            "-t",
            "-e",
            "no",
            "-f",
            "in-use,signal,security,ssid",
            "device",
            "wifi",
            "list",
        ]);
        if ok_list {
            st.networks = parse_wifi_networks(&output);
        }
        let (ok_known, output) = nmcli(&["-t", "-f", "NAME,TYPE", "connection", "show"]);
        if ok_known {
            st.known_ssids = parse_known_ssids(&output);
        }
    }
    st.scanning = false;
}

enum NetWake {
    Command(Value),
    Event,
}

fn spawn_net_events(tx: mpsc::Sender<NetWake>) {
    let mut dirs = vec![
        Path::new("/sys/class/net").to_path_buf(),
        Path::new("/sys/class/rfkill").to_path_buf(),
    ];
    for root in ["/sys/class/net", "/sys/class/rfkill"] {
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                }
            }
        }
    }
    for dir in dirs {
        let events = file_watch::watch_dir(&dir);
        let tx = tx.clone();
        thread::spawn(move || {
            while events.recv().is_ok() {
                if tx.send(NetWake::Event).is_err() {
                    break;
                }
            }
        });
    }
    thread::spawn(move || loop {
        let result = zbus::block_on(async {
            let connection = zbus::Connection::system().await?;
            let mut streams = Vec::new();
            for rule in [
                "type='signal',sender='org.freedesktop.NetworkManager',interface='org.freedesktop.NetworkManager'",
                "type='signal',sender='org.freedesktop.NetworkManager',interface='org.freedesktop.NetworkManager.Device'",
                "type='signal',sender='org.freedesktop.NetworkManager',interface='org.freedesktop.NetworkManager.Connection.Active'",
            ] {
                let rule = zbus::MatchRule::try_from(rule)?;
                streams.push(
                    zbus::MessageStream::for_match_rule(rule, &connection, None).await?,
                );
            }
            let mut combined = futures_util::stream::select_all(streams);
            while combined.next().await.is_some() {
                if tx.send(NetWake::Event).is_err() {
                    break;
                }
            }
            Ok::<(), zbus::Error>(())
        });
        let _ = result;
        thread::sleep(Duration::from_secs(5));
    });
}

fn net_loop(ctx: Ctx, rx: mpsc::Receiver<Value>) {
    let mut st = NetState {
        previous: None,
        last: None,
        ssid: String::new(),
        active_ssid: String::new(),
        networks: Vec::new(),
        known_ssids: Vec::new(),
        scanning: false,
        connecting: String::new(),
        last_error: String::new(),
        failed_ssid: String::new(),
        wifi_pending: String::new(),
        eth_pending: HashMap::new(),
        cycle: 0,
        sysfs: json!({}),
    };
    st.sysfs = read_net_sysfs();
    net_publish(&ctx, &mut st);
    net_refresh(&mut st);
    net_publish(&ctx, &mut st);

    let (wake_tx, wake_rx) = mpsc::channel::<NetWake>();
    let command_tx = wake_tx.clone();
    thread::spawn(move || {
        while let Ok(message) = rx.recv() {
            if command_tx.send(NetWake::Command(message)).is_err() {
                break;
            }
        }
    });
    spawn_net_events(wake_tx);
    let mut last_refresh = Instant::now();
    loop {
        match wake_rx.recv_timeout(Duration::from_secs(2)) {
            Ok(NetWake::Command(message)) => {
                let op = message.get("op").and_then(Value::as_str).unwrap_or("");
                match op {
                    "net.toggleWifi" => {
                        let on = message
                            .get("on")
                            .and_then(Value::as_bool)
                            .or_else(|| message.get("enabled").and_then(Value::as_bool))
                            .unwrap_or(false);
                        let target = if on { "on" } else { "off" };
                        st.wifi_pending = target.to_string();
                        st.last_error.clear();
                        net_publish(&ctx, &mut st);
                        let (ok, _) = nmcli(&["radio", "wifi", target]);
                        if !ok {
                            st.wifi_pending.clear();
                            st.last_error = "failed to toggle wifi".into();
                        }
                        st.sysfs = read_net_sysfs();
                        if on && ok {
                            net_scan(&mut st);
                        }
                        net_refresh(&mut st);
                        net_publish(&ctx, &mut st);
                    }
                    "net.scan" => {
                        net_scan(&mut st);
                        net_publish(&ctx, &mut st);
                    }
                    "net.connect" => {
                        let target = message
                            .get("ssid")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let password = message
                            .get("password")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        if !target.is_empty() && st.connecting.is_empty() {
                            st.connecting = target.clone();
                            st.last_error.clear();
                            st.failed_ssid.clear();
                            net_publish(&ctx, &mut st);
                            let (ok, output) = if password.is_empty() {
                                nmcli(&["device", "wifi", "connect", &target])
                            } else {
                                nmcli(&[
                                    "device",
                                    "wifi",
                                    "connect",
                                    &target,
                                    "password",
                                    &password,
                                ])
                            };
                            st.connecting.clear();
                            if ok {
                                st.active_ssid = target.clone();
                                st.ssid = target;
                                st.failed_ssid.clear();
                            } else {
                                st.last_error = format!("failed to connect to {}", target);
                                st.failed_ssid = target;
                                if !output.trim().is_empty() {
                                    eprintln!("sharkshelld: nmcli connect: {}", output.trim());
                                }
                            }
                            net_refresh(&mut st);
                            net_publish(&ctx, &mut st);
                        }
                    }
                    "net.disconnect" => {
                        let target = message
                            .get("ssid")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let iface = st
                            .sysfs
                            .get("wifi")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let (ok, output) = if !iface.is_empty() {
                            nmcli(&["device", "disconnect", &iface])
                        } else if !target.is_empty() {
                            nmcli(&["connection", "down", "id", &target])
                        } else {
                            (false, String::new())
                        };
                        if ok {
                            st.ssid.clear();
                            st.active_ssid.clear();
                            st.last_error.clear();
                            st.failed_ssid.clear();
                            net_refresh(&mut st);
                            net_scan(&mut st);
                        } else if !target.is_empty() || !iface.is_empty() {
                            st.last_error = format!(
                                "failed to disconnect {}",
                                if target.is_empty() { &iface } else { &target }
                            );
                            if !output.trim().is_empty() {
                                eprintln!("sharkshelld: nmcli disconnect: {}", output.trim());
                            }
                        }
                        net_publish(&ctx, &mut st);
                    }
                    "net.forget" => {
                        let target = message
                            .get("ssid")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        if !target.is_empty() && st.known_ssids.iter().any(|item| item == &target) {
                            let (ok, _) = nmcli(&["connection", "delete", &target]);
                            if ok {
                                st.known_ssids.retain(|item| item != &target);
                                st.last_error.clear();
                            } else {
                                st.last_error = format!("failed to forget {}", target);
                            }
                            net_publish(&ctx, &mut st);
                        }
                    }
                    "net.setEthernet" => {
                        let device = message
                            .get("device")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let on = message.get("on").and_then(Value::as_bool).unwrap_or(false);
                        if !device.is_empty() {
                            st.eth_pending.insert(device.clone(), on);
                            net_publish(&ctx, &mut st);
                            let (ok, _) = nmcli(&[
                                "device",
                                if on { "connect" } else { "disconnect" },
                                &device,
                            ]);
                            if !ok {
                                st.eth_pending.remove(&device);
                            }
                            net_refresh(&mut st);
                            net_publish(&ctx, &mut st);
                        }
                    }
                    _ => {}
                }
                if st.scanning {
                    st.scanning = false;
                }
                if !st.wifi_pending.is_empty() {
                    let radio = st
                        .sysfs
                        .get("radio")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if (st.wifi_pending == "on" && radio == "enabled")
                        || (st.wifi_pending == "off" && radio == "disabled")
                    {
                        st.wifi_pending.clear();
                    }
                }
                net_publish(&ctx, &mut st);
                last_refresh = Instant::now();
            }
            Ok(NetWake::Event) => {
                net_refresh(&mut st);
                net_publish(&ctx, &mut st);
                last_refresh = Instant::now();
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if last_refresh.elapsed() >= Duration::from_secs(30) {
                    net_refresh(&mut st);
                    last_refresh = Instant::now();
                }
                net_publish(&ctx, &mut st);
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

struct InputDevice {
    fd: libc::c_int,
    axes: HashMap<u16, i32>,
}

fn input_loop(idle_tx: mpsc::Sender<Value>) {
    let mut devices: HashMap<PathBuf, InputDevice> = HashMap::new();
    let mut last_emit: Option<Instant> = None;
    let mut next_scan = Instant::now();

    loop {
        let now = Instant::now();
        if devices.is_empty() || now >= next_scan {
            next_scan = now + Duration::from_secs(2);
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

        let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, 1000) };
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
                    } else if kind == EV_REL {
                        if value != 0 && (code == 0 || code == 1) {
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
                    let _ = idle_tx.send(json!({"type": "activity"}));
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
        && (!read_axes
            || bit_set(&axes, 0)
            || bit_set(&axes, 1)
            || bit_set(&axes, 16)
            || bit_set(&axes, 17));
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

fn lid_loop(idle_tx: mpsc::Sender<Value>) {
    loop {
        let mut device = None;
        if let Ok(entries) = fs::read_dir("/dev/input") {
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if !name.starts_with("event") {
                    continue;
                }
                if let Some((fd, closed)) = open_lid_switch(&path) {
                    device = Some((fd, closed));
                    break;
                }
            }
        }
        let Some((fd, mut last_closed)) = device else {
            thread::sleep(Duration::from_secs(2));
            continue;
        };
        let _inhibitor = hold_lid_switch_inhibitor();
        if last_closed {
            let _ = idle_tx.send(json!({"op": "idle.lid", "closed": true}));
        }
        loop {
            let mut poll = libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&mut poll, 1, 1000) };
            if ready < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }
            if ready == 0 {
                continue;
            }
            if poll.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                break;
            }
            if poll.revents & libc::POLLIN == 0 {
                continue;
            }
            let mut buf = [0u8; 24 * 64];
            let count = unsafe {
                libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len())
            };
            if count < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::WouldBlock {
                    continue;
                }
                break;
            }
            if count == 0 {
                continue;
            }
            for chunk in buf[..count as usize].chunks_exact(24) {
                let kind = u16::from_ne_bytes([chunk[16], chunk[17]]);
                let code = u16::from_ne_bytes([chunk[18], chunk[19]]);
                let value = i32::from_ne_bytes([chunk[20], chunk[21], chunk[22], chunk[23]]);
                if kind == EV_SW && code == SW_LID {
                    let closed = value != 0;
                    if closed != last_closed {
                        last_closed = closed;
                        let _ = idle_tx.send(json!({"op": "idle.lid", "closed": closed}));
                    }
                }
            }
        }
        unsafe {
            libc::close(fd);
        }
        thread::sleep(Duration::from_millis(500));
    }
}

fn open_lid_switch(path: &Path) -> Option<(libc::c_int, bool)> {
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
    let mut switches = [0u8; 96];
    let read_switches = unsafe {
        libc::ioctl(
            fd,
            eviocgbit(EV_SW as u32, switches.len() as u32),
            switches.as_mut_ptr(),
        )
    } >= 0;
    if !read_switches || !bit_set(&switches, SW_LID as u32) {
        unsafe {
            libc::close(fd);
        }
        return None;
    }
    let mut state = [0u8; 8];
    let closed = if unsafe { libc::ioctl(fd, eviocgsw(state.len() as u32), state.as_mut_ptr()) } >= 0
    {
        bit_set(&state, SW_LID as u32)
    } else {
        false
    };
    Some((fd, closed))
}

const EV_KEY: u16 = 0x01;
const EV_ABS: u16 = 0x03;
const EV_REL: u16 = 0x02;
const EV_SW: u16 = 0x05;
const SW_LID: u16 = 0;

fn eviocgbit(event_type: u32, length: u32) -> libc::c_ulong {
    const READ: u32 = 2;
    ((READ << 30) | (length << 16) | ((b'E' as u32) << 8) | (0x20 + event_type)) as libc::c_ulong
}

fn eviocgsw(length: u32) -> libc::c_ulong {
    const READ: u32 = 2;
    ((READ << 30) | (length << 16) | ((b'E' as u32) << 8) | 0x1b) as libc::c_ulong
}

fn bit_set(bits: &[u8], index: u32) -> bool {
    let byte = (index / 8) as usize;
    bits.get(byte)
        .map(|value| value & (1 << (index % 8)) != 0)
        .unwrap_or(false)
}

pub fn read_text(path: impl AsRef<Path>) -> String {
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

pub fn read_backlight() -> (bool, String, i64, i64) {
    let entries = match fs::read_dir("/sys/class/backlight") {
        Ok(entries) => entries,
        Err(_) => return (false, String::new(), -1, -1),
    };
    let mut candidates = Vec::new();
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
        let kind = fs::read_to_string(base.join("type"))
            .unwrap_or_default()
            .trim()
            .to_string();
        let rank = match kind.as_str() {
            "raw" => 0,
            "platform" => 1,
            "firmware" => 2,
            _ if !name.starts_with("acpi_video") => 1,
            _ => 2,
        };
        candidates.push((rank, name, value, max));
    }
    candidates.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| right.3.cmp(&left.3))
            .then_with(|| left.1.cmp(&right.1))
    });
    if let Some((_, name, value, max)) = candidates.into_iter().next() {
        return (true, name, value, max);
    }
    (false, String::new(), -1, -1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_ctx() -> Ctx {
        Ctx {
            clients: Arc::new(Mutex::new(Vec::new())),
            state: Arc::new(Mutex::new(SharedState::default())),
            ui: Arc::new(Mutex::new(ui_state::UiState::default())),
        }
    }

    #[test]
    fn socket_path_tracks_runtime_dir() {
        assert_eq!(
            socket_path_for(Some("/run/user/1000")),
            PathBuf::from("/run/user/1000/sharkshell.sock")
        );
        let fallback = socket_path_for(Some(""));
        assert_eq!(fallback.parent(), Some(Path::new("/tmp")));
        assert!(fallback
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("sharkshell-")));
    }

    #[test]
    fn ui_lock_changes_sync_idle_locked_once() {
        let ctx = test_ctx();
        let (audio_tx, _audio_rx) = mpsc::channel();
        let (idle_tx, idle_rx) = mpsc::channel();
        let (look_tx, _look_rx) = mpsc::channel();
        let (net_tx, _net_rx) = mpsc::channel();
        let (media_tx, _media_rx) = mpsc::channel();
        let (apps_tx, _apps_rx) = mpsc::channel();
        let routes = Routes {
            audio: audio_tx,
            idle: idle_tx,
            look: look_tx,
            net: net_tx,
            media: media_tx,
            apps: apps_tx,
        };

        handle_command(&ctx, &routes, json!({"op": "ui.lock", "locked": true}));
        assert!(ctx.ui.lock().unwrap().is_locked());
        assert_eq!(
            idle_rx.try_recv().unwrap(),
            json!({"op": "idle.locked", "locked": true})
        );

        handle_command(&ctx, &routes, json!({"op": "ui.lock", "locked": true}));
        assert!(idle_rx.try_recv().is_err());

        handle_command(&ctx, &routes, json!({"op": "ui.lock", "locked": false}));
        assert!(!ctx.ui.lock().unwrap().is_locked());
        assert_eq!(
            idle_rx.try_recv().unwrap(),
            json!({"op": "idle.locked", "locked": false})
        );
    }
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
