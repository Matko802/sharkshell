mod audio;
mod dsp;
mod fft;
mod pulse;

use std::env;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use audio::Audio;
use dsp::Dsp;

const SAMPLE_RATE: u32 = 48000;
const CHANNELS: u32 = 2;
const AUTOSENS: bool = true;
const NOISE_REDUCTION: f64 = 0.2;
const LOWER_CUTOFF: u32 = 50;
const HIGHER_CUTOFF: u32 = 8000;
const SENSITIVITY: f64 = 100.0;
const SOURCE: &str = "auto";

#[derive(Clone, Copy, Debug)]
pub enum RawMode {
    Bars,
    Wave,
    Oscilloscope,
}

pub fn parse_mode(text: &str) -> RawMode {
    match text.to_ascii_lowercase().as_str() {
        "wave" => RawMode::Wave,
        "oscilloscope" => RawMode::Oscilloscope,
        _ => RawMode::Bars,
    }
}

fn state_path() -> String {
    if let Some(path) = env::var("SHARKVIS_STATE").ok().filter(|p| !p.trim().is_empty()) {
        return path;
    }
    if let Ok(rt) = env::var("XDG_RUNTIME_DIR") {
        if !rt.is_empty() {
            return format!("{}/sharkvis/state", rt.trim_end_matches('/'));
        }
    }
    let uid = unsafe { libc::getuid() };
    format!("/tmp/sharkvis-{}.state", uid)
}

fn read_sens() -> Option<f64> {
    if env::var_os("SHARKVIS_NO_STATE").is_some() {
        return None;
    }
    let path = state_path();
    let meta = fs::metadata(&path).ok()?;
    let age = SystemTime::now()
        .duration_since(meta.modified().ok()?)
        .ok()?;
    if age > Duration::from_millis(30000) {
        return None;
    }
    let text = fs::read_to_string(&path).ok()?;
    for tok in text.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
        if let Some(v) = tok.strip_prefix("sens=") {
            if let Ok(f) = v.parse::<f64>() {
                if f.is_finite() && f > 0.0 && f < 1e6 {
                    return Some(f);
                }
                return None;
            }
        }
    }
    None
}

fn sleep_until(deadline: Instant, stop: &AtomicBool) {
    loop {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let now = Instant::now();
        if now >= deadline {
            return;
        }
        let remaining = deadline.saturating_duration_since(now);
        thread::sleep(remaining.min(Duration::from_millis(10)));
    }
}

pub fn run<F>(mode: RawMode, bars: usize, fps: u32, stop: &AtomicBool, mut emit: F)
where
    F: FnMut(Vec<f64>),
{
    let bars = bars.max(1);
    let fps = fps.clamp(1, 240);
    let stereo = CHANNELS > 1;

    let mut dsp = [
        Dsp::new(
            bars,
            SAMPLE_RATE,
            AUTOSENS,
            NOISE_REDUCTION,
            LOWER_CUTOFF,
            HIGHER_CUTOFF,
        ),
        Dsp::new(
            bars,
            SAMPLE_RATE,
            AUTOSENS,
            NOISE_REDUCTION,
            LOWER_CUTOFF,
            HIGHER_CUTOFF,
        ),
    ];
    dsp[0].display_fps = fps as f64;
    dsp[1].display_fps = fps as f64;
    dsp[0].sens_scale = SENSITIVITY / 100.0;
    dsp[1].sens_scale = SENSITIVITY / 100.0;

    if let Some(rsens) = read_sens() {
        dsp[0].sens = rsens;
        dsp[0].sens_init = false;
        dsp[1].sens = rsens;
        dsp[1].sens_init = false;
    }

    let max_frames = dsp[0].render_frame_size().max(
        (SAMPLE_RATE as usize / fps as usize).saturating_mul(2),
    );
    let mut audio = Audio::new(max_frames);
    audio.start(SOURCE, SAMPLE_RATE, CHANNELS);

    let frame_dur = Duration::from_nanos(1_000_000_000u64 / fps as u64);
    let mut next = Instant::now();
    let mut h0 = vec![0.0f64; bars];
    let mut h1 = vec![0.0f64; bars];
    let mut last: Vec<f64> = Vec::new();
    let mut last_r: Vec<f64> = Vec::new();

    while !stop.load(Ordering::SeqCst) {
        let (n, sl, sr) = audio.consume();
        if n > 0 {
            if let Some(s) = sl {
                last.clear();
                last.extend_from_slice(&s[..n.min(s.len())]);
            }
            if let Some(s) = sr.or(sl) {
                last_r.clear();
                last_r.extend_from_slice(&s[..n.min(s.len())]);
            }
        }
        dsp[0].execute(sl, n, &mut h0);
        if stereo {
            dsp[1].execute(sr.or(sl), n, &mut h1);
        }
        if audio.failed() {
            eprintln!("sharkshell: visualizer audio failed: {}", audio.error());
            break;
        }
        let mut arr = Vec::with_capacity(if matches!(mode, RawMode::Oscilloscope) {
            bars * 2
        } else {
            bars
        });
        match mode {
            RawMode::Bars => {
                for i in 0..bars {
                    let v = if stereo {
                        (h0[i] + h1[i]) * 50.0
                    } else {
                        h0[i] * 100.0
                    };
                    arr.push(v.clamp(0.0, 100.0).round());
                }
            }
            RawMode::Wave => {
                for i in 0..bars {
                    let v = if last.is_empty() {
                        50.0
                    } else {
                        let s = last[(i * last.len()) / bars].clamp(-1.0, 1.0);
                        50.0 + 50.0 * s
                    };
                    arr.push(v.clamp(0.0, 100.0).round());
                }
            }
            RawMode::Oscilloscope => {
                for i in 0..bars {
                    let (l, r) = if last.is_empty() {
                        (50.0, 50.0)
                    } else {
                        let sl = last[(i * last.len()) / bars].clamp(-1.0, 1.0);
                        let sr = if last_r.is_empty() {
                            sl
                        } else {
                            last_r[(i * last_r.len()) / bars].clamp(-1.0, 1.0)
                        };
                        (50.0 + 50.0 * sl, 50.0 + 50.0 * sr)
                    };
                    arr.push(l.clamp(0.0, 100.0).round());
                    arr.push(r.clamp(0.0, 100.0).round());
                }
            }
        }
        if !arr.is_empty() {
            emit(arr);
        }
        let now = Instant::now();
        if next.checked_duration_since(now).is_some() {
            sleep_until(next, stop);
            next = next
                .checked_add(frame_dur)
                .unwrap_or_else(Instant::now);
        } else {
            next = now
                .checked_add(frame_dur)
                .unwrap_or_else(Instant::now);
        }
    }

    audio.stop();
}
