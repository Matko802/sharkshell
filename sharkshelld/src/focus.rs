use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::Value;

fn norm(input: &str) -> String {
    input
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .map(|ch| ch.to_ascii_lowercase())
        .collect()
}

fn window_title(window: &Value) -> &str {
    window
        .get("title")
        .and_then(Value::as_str)
        .filter(|title| !title.is_empty())
        .unwrap_or("")
}

fn timestamp(window: &Value) -> f64 {
    let Some(stamp) = window.get("focus_timestamp").and_then(Value::as_object) else {
        return 0.0;
    };
    let secs = stamp.get("secs").and_then(Value::as_f64).unwrap_or(0.0);
    let nanos = stamp.get("nanos").and_then(Value::as_f64).unwrap_or(0.0);
    secs + nanos / 1e9
}

fn window_key(window: &Value) -> (i64, f64, i64) {
    let time = timestamp(window);
    let has_time = if time > 0.0 { 1 } else { 0 };
    let id = window.get("id").and_then(Value::as_i64).unwrap_or(0);
    (has_time, time, id)
}

fn key_order(a: (i64, f64, i64), b: (i64, f64, i64)) -> Ordering {
    a.0.cmp(&b.0)
        .then(a.1.partial_cmp(&b.1).unwrap_or(Ordering::Equal))
        .then(a.2.cmp(&b.2))
}

fn scored_order(a: (i64, (i64, f64, i64)), b: (i64, (i64, f64, i64))) -> Ordering {
    a.0.cmp(&b.0).then(key_order(a.1, b.1))
}

fn ancestors(pid: i64) -> Vec<i64> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut current = pid;
    while current > 0 && !seen.contains(&current) {
        seen.insert(current);
        let mut parent = 0i64;
        if let Ok(status) = fs::read_to_string(format!("/proc/{current}/status")) {
            for line in status.lines() {
                if let Some(rest) = line.strip_prefix("PPid:") {
                    if let Some(value) = rest.split_whitespace().next() {
                        parent = value.parse().unwrap_or(0);
                    }
                    break;
                }
            }
        }
        current = parent;
        if current > 0 {
            out.push(current);
        }
    }
    out
}

fn niri_windows() -> Option<Vec<Value>> {
    let path = crate::niri_socket()?;
    let mut writer = UnixStream::connect(path).ok()?;
    let _ = writer.set_read_timeout(Some(Duration::from_secs(2)));
    let reader_stream = writer.try_clone().ok()?;
    let mut reader = BufReader::new(reader_stream);
    writer.write_all(b"\"Windows\"\n").ok()?;
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let value: Value = serde_json::from_str(line.trim()).ok()?;
    value
        .get("Ok")?
        .get("Windows")?
        .as_array()
        .cloned()
}

fn focus_window(id: &Value) -> bool {
    let Some(id) = id.as_i64() else {
        return false;
    };
    let id_text = id.to_string();
    let mut command = Command::new("niri");
    command
        .args(["msg", "action", "focus-window", "--id", &id_text])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(socket) = crate::niri_socket() {
        command.env("NIRI_SOCKET", socket);
    }
    command.status().map(|status| status.success()).unwrap_or(false)
}

pub fn focus_pid(pid: i64, app: &str) {
    let mut raw = app.trim().to_lowercase();
    if let Some(stripped) = raw.strip_suffix(".desktop") {
        raw = stripped.to_string();
    }
    if pid <= 0 && raw.is_empty() {
        return;
    }
    let target = norm(&raw);
    let Some(wins) = niri_windows() else {
        return;
    };
    if wins.is_empty() {
        return;
    }

    let mut best: Option<(i64, (i64, f64, i64), usize)> = None;

    if pid > 0 {
        let mut wins_by_pid: HashMap<i64, Vec<usize>> = HashMap::new();
        for (index, window) in wins.iter().enumerate() {
            let window_pid = window.get("pid").and_then(Value::as_i64).unwrap_or(0);
            if window_pid > 0 {
                wins_by_pid.entry(window_pid).or_default().push(index);
            }
        }

        let mut chain = vec![pid];
        chain.extend(ancestors(pid));
        for ancestor in chain {
            let Some(candidates) = wins_by_pid.get(&ancestor) else {
                continue;
            };
            let mut ordered = candidates.clone();
            ordered.sort_by(|&a, &b| {
                let wa = &wins[a];
                let wb = &wins[b];
                let rank_a = if !target.is_empty() && norm(window_title(wa)).contains(target.as_str())
                {
                    0
                } else {
                    1
                };
                let rank_b = if !target.is_empty() && norm(window_title(wb)).contains(target.as_str())
                {
                    0
                } else {
                    1
                };
                rank_a
                    .cmp(&rank_b)
                    .then(
                        timestamp(wb)
                            .partial_cmp(&timestamp(wa))
                            .unwrap_or(Ordering::Equal),
                    )
                    .then(
                        wa.get("id")
                            .and_then(Value::as_i64)
                            .unwrap_or(0)
                            .cmp(&wb.get("id").and_then(Value::as_i64).unwrap_or(0)),
                    )
            });
            if let Some(&index) = ordered.first() {
                let key = (5, window_key(&wins[index]));
                let replace = match best {
                    None => true,
                    Some((score, best_key, _)) => {
                        scored_order(key, (score, best_key)) == Ordering::Greater
                    }
                };
                if replace {
                    best = Some((key.0, key.1, index));
                }
            }
            break;
        }
    }

    if best.is_none() && !target.is_empty() {
        for (index, window) in wins.iter().enumerate() {
            let app_id = norm(
                window
                    .get("app_id")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            );
            let title = norm(window_title(window));
            let score = if app_id == target {
                3
            } else if !app_id.is_empty()
                && (app_id.contains(target.as_str()) || target.contains(app_id.as_str()))
            {
                2
            } else if !title.is_empty() && title.contains(target.as_str()) {
                1
            } else {
                continue;
            };
            let key = (score, window_key(window));
            let replace = match best {
                None => true,
                Some((best_score, best_key, _)) => {
                    scored_order(key, (best_score, best_key)) == Ordering::Greater
                }
            };
            if replace {
                best = Some((key.0, key.1, index));
            }
        }
    }

    if let Some((_, _, index)) = best {
        if let Some(id) = wins[index].get("id") {
            focus_window(id);
        }
    }
}
