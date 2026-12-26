use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

pub fn spawn_volume_watch() -> (Receiver<()>, Arc<AtomicBool>) {
    let (signal_tx, signal_rx) = mpsc::channel();
    let alive = Arc::new(AtomicBool::new(false));
    let thread_alive = alive.clone();
    thread::spawn(move || pipewire_volume_watch(signal_tx, thread_alive));
    (signal_rx, alive)
}

fn pipewire_volume_watch(signal: mpsc::Sender<()>, alive: Arc<AtomicBool>) {
    loop {
        let mut child = match Command::new("pw-mon")
            .args(["-N", "-o", "-a", "-p"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(_) => {
                alive.store(false, Ordering::Relaxed);
                thread::sleep(Duration::from_secs(1));
                continue;
            }
        };
        alive.store(true, Ordering::Relaxed);
        let mut sink_id = default_sink_id();
        let mut stop = false;
        if let Some(stdout) = child.stdout.take() {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            let mut changed = false;
            let mut node = false;
            let mut metadata = false;
            let mut object_id: Option<u64> = None;
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    if changed && metadata {
                        let next = default_sink_id();
                        if next != sink_id {
                            sink_id = next;
                            if signal.send(()).is_err() {
                                stop = true;
                                break;
                            }
                        }
                    } else if changed && node {
                        if sink_id.is_none() {
                            sink_id = default_sink_id();
                        }
                        if object_id.is_some() && object_id == sink_id {
                            if signal.send(()).is_err() {
                                stop = true;
                                break;
                            }
                        }
                    }
                    changed = false;
                    node = false;
                    metadata = false;
                    object_id = None;
                    continue;
                }
                if trimmed == "changed:" {
                    changed = true;
                    node = false;
                    metadata = false;
                    object_id = None;
                } else if changed {
                    if let Some(rest) = trimmed.strip_prefix("id:") {
                        object_id = rest.trim().parse::<u64>().ok();
                    } else if let Some(rest) = trimmed.strip_prefix("type:") {
                        node = rest.contains("PipeWire:Interface:Node");
                        metadata = rest.contains("PipeWire:Interface:Metadata");
                    }
                }
            }
        }
        alive.store(false, Ordering::Relaxed);
        let _ = child.kill();
        let _ = child.wait();
        if stop {
            return;
        }
        thread::sleep(Duration::from_millis(500));
    }
}

fn default_sink_id() -> Option<u64> {
    let output = Command::new("wpctl")
        .args(["inspect", "@DEFAULT_AUDIO_SINK@"])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let first = text.lines().next()?.trim();
    let rest = first.strip_prefix("id")?.trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u64>().ok()
}
