use std::process::{Command, Stdio};
use std::sync::{mpsc, Mutex, OnceLock};
use std::thread;

static SENDER: OnceLock<Mutex<mpsc::Sender<f64>>> = OnceLock::new();

fn sender() -> &'static Mutex<mpsc::Sender<f64>> {
    SENDER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<f64>();
        thread::spawn(move || worker(rx));
        Mutex::new(tx)
    })
}

pub fn set(value: f64) {
    let value = value.clamp(0.0, 1.0);
    let guard = sender().lock().unwrap_or_else(|error| error.into_inner());
    let _ = guard.send(value);
}

fn worker(rx: mpsc::Receiver<f64>) {
    while let Ok(mut value) = rx.recv() {
        while let Ok(next) = rx.try_recv() {
            value = next;
        }
        apply(value);
    }
}

fn apply(value: f64) {
    let percent = (value * 100.0).round() as i64;
    let device = crate::read_backlight().1;
    let script = format!(
        "if command -v brightnessctl >/dev/null 2>&1; then brightnessctl --quiet set {percent}%; elif [ -n \"{device}\" ]; then m=$(cat /sys/class/backlight/{device}/max_brightness 2>/dev/null); v=$((m * {percent} / 100)); [ \"$v\" -lt 1 ] && v=1; busctl call org.freedesktop.login1 /org/freedesktop/login1 org.freedesktop.login1.Manager SetBrightness ssu backlight \"{device}\" \"$v\"; fi"
    );
    let _ = Command::new("bash")
        .args(["-c", &script])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
