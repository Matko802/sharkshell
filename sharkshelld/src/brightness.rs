use std::fs;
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
    let value = value.clamp(0.0, 1.0);
    let (available, device, _current, max) = crate::read_backlight();
    if !available || device.is_empty() || max <= 0 {
        return;
    }
    let target = ((max as f64 * value).round() as i64).clamp(0, max);
    let path = format!("/sys/class/backlight/{device}/brightness");
    if fs::write(&path, format!("{target}\n")).is_ok() {
        return;
    }
    let bctl = Command::new("brightnessctl")
        .args([
            "--quiet",
            "--device",
            &device,
            "set",
            &target.to_string(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    if bctl {
        return;
    }
    let _ = Command::new("busctl")
        .args([
            "call",
            "org.freedesktop.login1",
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
            "SetBrightness",
            "ssu",
            "backlight",
            &device,
            &target.to_string(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
