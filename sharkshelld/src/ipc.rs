use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use serde_json::{json, Value};

use crate::{audio_watch, settings, Ctx, Routes};

pub(crate) const TARGETS: &[(&str, &[&str])] = &[
    ("bar", &["toggle", "show", "hide", "menu"]),
    ("clock", &["toggle", "open", "close"]),
    ("control", &["toggle", "close"]),
    ("settings", &["toggle", "open", "close"]),
    ("apps", &["calculator"]),
    ("lock", &["lock", "toggleBlur", "setBlur"]),
    (
        "idle",
        &["setLock", "setScreenOff", "setLockedScreenOff", "setSuspend"],
    ),
    ("audio", &["up", "down", "mute"]),
    ("brightness", &["set", "up", "down"]),
    ("keyboard-brightness", &["set", "up", "down"]),
    ("perf", &["set", "cycle", "get"]),
    ("icontheme", &["set", "cycle", "rescan", "state"]),
    ("power", &["toggle", "close"]),
    ("launcher", &["toggle", "close"]),
    ("emoji", &["toggle", "close", "update"]),
    ("clipboard", &["toggle", "close"]),
    ("wallpaper", &["toggle", "close", "openDesktop", "openLock"]),
    ("avatar", &["toggle", "open", "close", "clear"]),
    ("colorpicker", &["toggle", "close"]),
    ("media", &["playPause", "next", "previous"]),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IpcRequest {
    pub target: String,
    pub action: String,
    pub args: Vec<String>,
}

impl IpcRequest {
    pub(crate) fn from_cli(args: &[String]) -> Result<Self, String> {
        let usage = "usage: sharkshell ipc call <target> <action> [args...]";
        if args.first().map(String::as_str) != Some("ipc")
            || args.get(1).map(String::as_str) != Some("call")
        {
            return Err(usage.to_string());
        }
        let target = args
            .get(2)
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| usage.to_string())?;
        let action = args
            .get(3)
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| usage.to_string())?;
        Ok(Self {
            target: target.to_string(),
            action: action.to_string(),
            args: args[4..].to_vec(),
        })
    }

    pub(crate) fn from_message(message: &Value) -> Result<Self, String> {
        let target = message
            .get("target")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "missing ipc target".to_string())?;
        let action = message
            .get("action")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "missing ipc action".to_string())?;
        let mut args = Vec::new();
        if let Some(raw) = message.get("args") {
            if !raw.is_null() {
                let items = raw
                    .as_array()
                    .ok_or_else(|| "ipc args must be an array".to_string())?;
                for item in items {
                    args.push(match item {
                        Value::String(value) => value.clone(),
                        Value::Number(value) => value.to_string(),
                        Value::Bool(value) => value.to_string(),
                        _ => {
                            return Err(
                                "ipc args must be strings, numbers, or booleans".to_string()
                            )
                        }
                    });
                }
            }
        }
        Ok(Self {
            target: target.to_string(),
            action: action.to_string(),
            args,
        })
    }

    pub(crate) fn to_message(&self) -> Value {
        json!({
            "op": "ipc.call",
            "target": self.target,
            "action": self.action,
            "args": self.args,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct IpcReply {
    ok: bool,
    value: Value,
    error: Option<String>,
}

impl IpcReply {
    pub(crate) fn ok() -> Self {
        Self {
            ok: true,
            value: Value::Null,
            error: None,
        }
    }

    pub(crate) fn value(value: Value) -> Self {
        Self {
            ok: true,
            value,
            error: None,
        }
    }

    pub(crate) fn error(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            value: Value::Null,
            error: Some(message.into()),
        }
    }

    pub(crate) fn to_json(&self) -> Value {
        if self.ok {
            json!({
                "type": "ipc_reply",
                "ok": true,
                "value": self.value,
            })
        } else {
            json!({
                "type": "ipc_reply",
                "ok": false,
                "error": self.error.clone().unwrap_or_default(),
            })
        }
    }

    pub(crate) fn from_json(message: &Value) -> Result<Value, String> {
        if message.get("type").and_then(Value::as_str) != Some("ipc_reply") {
            return Err("invalid ipc reply".to_string());
        }
        if message.get("ok").and_then(Value::as_bool) == Some(true) {
            return Ok(message.get("value").cloned().unwrap_or(Value::Null));
        }
        Err(message
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("ipc call failed")
            .to_string())
    }
}

pub(crate) fn list_text() -> String {
    let mut out = String::new();
    for (target, actions) in TARGETS {
        for action in *actions {
            out.push_str(target);
            out.push(' ');
            out.push_str(action);
            out.push('\n');
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
enum Mapped {
    Bridge {
        target: String,
        action: String,
        args: Vec<Value>,
    },
    Op(Value),
    BarMenu {
        section: String,
        screen: String,
        tab: i64,
    },
    SettingsOpen,
    AudioStep(i32),
    BrightnessSet(f64),
    BrightnessStep(i32),
    KeyboardBrightnessSet(f64),
    KeyboardBrightnessStep(i64),
    PerfGet,
    IconThemeSet(String),
    IconThemeCycle,
    IconThemeRescan,
    IconThemeState,
    Calculator,
}

fn known_actions(target: &str) -> Option<&'static [&'static str]> {
    TARGETS
        .iter()
        .find(|(name, _)| *name == target)
        .map(|(_, actions)| *actions)
}

fn expect_args(request: &IpcRequest, expected: usize) -> Result<(), String> {
    if request.args.len() != expected {
        let plural = if expected == 1 { "" } else { "s" };
        return Err(format!(
            "{} {} expects {} argument{}, got {}",
            request.target,
            request.action,
            expected,
            plural,
            request.args.len()
        ));
    }
    Ok(())
}

fn arg<'a>(request: &'a IpcRequest, index: usize) -> Result<&'a str, String> {
    request
        .args
        .get(index)
        .map(String::as_str)
        .ok_or_else(|| format!("missing argument {} for {}", index + 1, request.action))
}

fn parse_bool(value: &str) -> Result<bool, String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        _ => Err(format!("invalid boolean argument: {value}")),
    }
}

fn parse_number(value: &str) -> Result<f64, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err("invalid number argument: empty".to_string());
    }
    let parsed: f64 = trimmed
        .parse()
        .map_err(|_| format!("invalid number argument: {value}"))?;
    if !parsed.is_finite() {
        return Err(format!("invalid number argument: {value}"));
    }
    Ok(parsed)
}

fn parse_i64(value: &str) -> Result<i64, String> {
    value
        .trim()
        .parse::<i64>()
        .map_err(|_| format!("invalid integer argument: {value}"))
}

fn parse_clamped_int(value: &str, min: i64, max: i64) -> Result<i64, String> {
    let number = parse_number(value)?;
    let rounded = (number + 0.5).floor();
    let clamped = rounded.max(min as f64).min(max as f64);
    Ok(clamped as i64)
}

fn bridge(target: &str, action: &str, args: Vec<Value>) -> Mapped {
    Mapped::Bridge {
        target: target.to_string(),
        action: action.to_string(),
        args,
    }
}

fn resolve(request: &IpcRequest) -> Result<Mapped, String> {
    let actions = known_actions(&request.target)
        .ok_or_else(|| format!("unknown ipc target: {}", request.target))?;
    if !actions.contains(&request.action.as_str()) {
        return Err(format!(
            "unknown ipc action: {} {}",
            request.target, request.action
        ));
    }
    let target = request.target.as_str();
    let action = request.action.as_str();
    Ok(match (target, action) {
        ("bar", "toggle") | ("bar", "show") | ("bar", "hide") => {
            expect_args(request, 0)?;
            bridge(target, action, Vec::new())
        }
        ("bar", "menu") => {
            expect_args(request, 3)?;
            let section = arg(request, 0)?.trim().to_string();
            if !matches!(section.as_str(), "clock" | "control" | "quick" | "settings") {
                return Err(format!("unknown bar menu section: {section}"));
            }
            let screen = arg(request, 1)?.to_string();
            let tab = parse_i64(arg(request, 2)?)?;
            Mapped::BarMenu {
                section,
                screen,
                tab,
            }
        }
        ("clock", "toggle") => {
            expect_args(request, 0)?;
            Mapped::Op(json!({"op": "ui.clock.toggle", "screen": ""}))
        }
        ("clock", "open") => {
            expect_args(request, 0)?;
            Mapped::Op(json!({"op": "ui.clock.open"}))
        }
        ("clock", "close") => {
            expect_args(request, 0)?;
            Mapped::Op(json!({"op": "ui.clock.close"}))
        }
        ("control", "toggle") => {
            expect_args(request, 0)?;
            Mapped::Op(json!({"op": "ui.control.toggle", "screen": ""}))
        }
        ("control", "close") => {
            expect_args(request, 0)?;
            Mapped::Op(json!({"op": "ui.control.close"}))
        }
        ("settings", "toggle") => {
            expect_args(request, 0)?;
            Mapped::Op(json!({"op": "ui.settings.toggle", "screen": ""}))
        }
        ("settings", "open") => {
            expect_args(request, 0)?;
            Mapped::SettingsOpen
        }
        ("settings", "close") => {
            expect_args(request, 0)?;
            Mapped::Op(json!({"op": "ui.settings.close"}))
        }
        ("apps", "calculator") => {
            expect_args(request, 0)?;
            Mapped::Calculator
        }
        ("lock", "lock") => {
            expect_args(request, 0)?;
            Mapped::Op(json!({"op": "ui.lock", "locked": true}))
        }
        ("lock", "toggleBlur") => {
            expect_args(request, 0)?;
            bridge(target, action, Vec::new())
        }
        ("lock", "setBlur") => {
            expect_args(request, 1)?;
            let value = parse_bool(arg(request, 0)?)?;
            bridge(target, action, vec![json!(value)])
        }
        ("idle", "setLock") => {
            expect_args(request, 1)?;
            let value = parse_clamped_int(arg(request, 0)?, 0, 1800)?;
            Mapped::Op(json!({"op": "idle.setLockTimeout", "value": value}))
        }
        ("idle", "setScreenOff") => {
            expect_args(request, 1)?;
            let value = parse_clamped_int(arg(request, 0)?, 0, 1800)?;
            Mapped::Op(json!({"op": "idle.setScreenOffDelay", "value": value}))
        }
        ("idle", "setLockedScreenOff") => {
            expect_args(request, 1)?;
            let value = parse_clamped_int(arg(request, 0)?, -1, 3600)?;
            Mapped::Op(json!({"op": "idle.setLockedScreenOffDelay", "value": value}))
        }
        ("idle", "setSuspend") => {
            expect_args(request, 1)?;
            let value = parse_clamped_int(arg(request, 0)?, 0, 3600)?;
            Mapped::Op(json!({"op": "idle.setSuspendTimeout", "value": value}))
        }
        ("audio", "up") => {
            expect_args(request, 0)?;
            Mapped::AudioStep(5)
        }
        ("audio", "down") => {
            expect_args(request, 0)?;
            Mapped::AudioStep(-5)
        }
        ("audio", "mute") => {
            expect_args(request, 0)?;
            Mapped::Op(json!({"op": "audio.toggleMute"}))
        }
        ("brightness", "set") => {
            expect_args(request, 1)?;
            let value = parse_number(arg(request, 0)?)?;
            let value = (value / 100.0).clamp(0.0, 1.0);
            Mapped::BrightnessSet(value)
        }
        ("brightness", "up") => {
            expect_args(request, 0)?;
            Mapped::BrightnessStep(5)
        }
        ("brightness", "down") => {
            expect_args(request, 0)?;
            Mapped::BrightnessStep(-5)
        }
        ("keyboard-brightness", "set") => {
            expect_args(request, 1)?;
            let value = parse_number(arg(request, 0)?)?;
            let value = (value / 100.0).clamp(0.0, 1.0);
            Mapped::KeyboardBrightnessSet(value)
        }
        ("keyboard-brightness", "up") => {
            expect_args(request, 0)?;
            Mapped::KeyboardBrightnessStep(1)
        }
        ("keyboard-brightness", "down") => {
            expect_args(request, 0)?;
            Mapped::KeyboardBrightnessStep(-1)
        }
        ("perf", "set") => {
            expect_args(request, 1)?;
            let mode = arg(request, 0)?.to_string();
            Mapped::Op(json!({"op": "perf.set", "mode": mode}))
        }
        ("perf", "cycle") => {
            expect_args(request, 0)?;
            Mapped::Op(json!({"op": "perf.cycle"}))
        }
        ("perf", "get") => {
            expect_args(request, 0)?;
            Mapped::PerfGet
        }
        ("icontheme", "set") => {
            expect_args(request, 1)?;
            let name = crate::look::icon_theme_name(arg(request, 0)?);
            Mapped::IconThemeSet(name)
        }
        ("icontheme", "cycle") => {
            expect_args(request, 0)?;
            Mapped::IconThemeCycle
        }
        ("icontheme", "rescan") => {
            expect_args(request, 0)?;
            Mapped::IconThemeRescan
        }
        ("icontheme", "state") => {
            expect_args(request, 0)?;
            Mapped::IconThemeState
        }
        ("power", "toggle") => {
            expect_args(request, 0)?;
            Mapped::Op(json!({"op": "ui.power.toggle"}))
        }
        ("power", "close") => {
            expect_args(request, 0)?;
            Mapped::Op(json!({"op": "ui.power.forceClose"}))
        }
        ("launcher", "toggle") => {
            expect_args(request, 0)?;
            Mapped::Op(json!({"op": "ui.launcher.toggle"}))
        }
        ("launcher", "close") => {
            expect_args(request, 0)?;
            Mapped::Op(json!({"op": "ui.launcher.forceClose"}))
        }
        ("emoji", "toggle") | ("emoji", "close") | ("emoji", "update") => {
            expect_args(request, 0)?;
            bridge(target, action, Vec::new())
        }
        ("clipboard", "toggle") | ("clipboard", "close") => {
            expect_args(request, 0)?;
            bridge(target, action, Vec::new())
        }
        ("wallpaper", "toggle")
        | ("wallpaper", "close")
        | ("wallpaper", "openDesktop")
        | ("wallpaper", "openLock") => {
            expect_args(request, 0)?;
            bridge(target, action, Vec::new())
        }
        ("avatar", "toggle") | ("avatar", "open") | ("avatar", "close") => {
            expect_args(request, 0)?;
            bridge(target, action, Vec::new())
        }
        ("avatar", "clear") => {
            expect_args(request, 0)?;
            Mapped::Op(json!({"op": "avatar.clear"}))
        }
        ("colorpicker", "toggle") | ("colorpicker", "close") => {
            expect_args(request, 0)?;
            bridge(target, action, Vec::new())
        }
        ("media", "playPause") => {
            expect_args(request, 0)?;
            Mapped::Op(json!({"op": "media.playPause"}))
        }
        ("media", "next") => {
            expect_args(request, 0)?;
            Mapped::Op(json!({"op": "media.next"}))
        }
        ("media", "previous") => {
            expect_args(request, 0)?;
            Mapped::Op(json!({"op": "media.previous"}))
        }
        _ => return Err(format!("unknown ipc action: {target} {action}")),
    })
}

fn snapshot_field(ctx: &Ctx, kind: &str, field: &str) -> Option<Value> {
    let state = ctx.state.lock().unwrap();
    state
        .snapshots
        .get(kind)
        .and_then(|message| message.get(field))
        .cloned()
}

fn current_icon_theme(ctx: &Ctx) -> String {
    let doc = settings::load();
    if let Some(value) = settings::get_str(&doc, "appearance", "iconTheme") {
        return crate::look::icon_theme_name(value);
    }
    if let Some(value) = snapshot_field(ctx, "theme", "iconTheme")
        .and_then(|value| value.as_str().map(str::to_string))
    {
        return crate::look::icon_theme_name(&value);
    }
    crate::look::DEFAULT_ICON_THEME.to_string()
}

fn settings_start_tab(ctx: &Ctx) -> i64 {
    snapshot_field(ctx, "ui_state", "settings_start_tab")
        .and_then(|value| value.as_i64())
        .unwrap_or(0)
}

fn apply_icon_theme(ctx: &Ctx, routes: &Routes, name: &str) {
    let name = crate::look::icon_theme_name(name);
    crate::handle_command(
        ctx,
        routes,
        json!({
            "op": "settings.store.set",
            "section": "appearance",
            "key": "iconTheme",
            "value": name,
        }),
    );
    crate::handle_command(
        ctx,
        routes,
        json!({"op": "theme.setIconTheme", "theme": name}),
    );
}

fn launch_detached(program: &str) -> Result<(), String> {
    let executable =
        std::env::current_exe().map_err(|error| format!("failed to locate sharkshelld: {error}"))?;
    let status = Command::new(executable)
        .arg0("sharkshelld")
        .arg("spawn-detached")
        .arg("--")
        .arg(program)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| format!("failed to launch {program}: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("failed to launch {program}"))
    }
}

fn execute(ctx: &Ctx, routes: &Routes, mapped: Mapped) -> Result<Value, String> {
    match mapped {
        Mapped::Op(message) => {
            crate::handle_command(ctx, routes, message);
            Ok(Value::Null)
        }
        Mapped::Bridge {
            target,
            action,
            args,
        } => {
            crate::handle_command(
                ctx,
                routes,
                json!({
                    "op": "ipc.command",
                    "target": target,
                    "action": action,
                    "args": args,
                }),
            );
            Ok(Value::Null)
        }
        Mapped::BarMenu {
            section,
            screen,
            tab,
        } => {
            let message = match section.as_str() {
                "clock" => json!({"op": "ui.clock.toggle", "screen": screen}),
                "control" | "quick" => json!({"op": "ui.control.toggle", "screen": screen}),
                "settings" => json!({"op": "ui.settings.openTab", "tab": tab, "screen": screen}),
                _ => return Err(format!("unknown bar menu section: {section}")),
            };
            crate::handle_command(ctx, routes, message);
            Ok(Value::Null)
        }
        Mapped::SettingsOpen => {
            let tab = settings_start_tab(ctx);
            crate::handle_command(
                ctx,
                routes,
                json!({"op": "ui.settings.openTab", "tab": tab, "screen": ""}),
            );
            Ok(Value::Null)
        }
        Mapped::AudioStep(delta) => {
            let volume = audio_watch::snapshot().vol;
            let base = if volume < 0 { 50 } else { volume };
            let next = (base + delta).clamp(0, 100);
            crate::handle_command(
                ctx,
                routes,
                json!({"op": "audio.setVol", "value": next}),
            );
            Ok(Value::Null)
        }
        Mapped::BrightnessSet(value) => {
            crate::handle_command(
                ctx,
                routes,
                json!({"op": "brightness.set", "value": value}),
            );
            Ok(Value::Null)
        }
        Mapped::BrightnessStep(delta) => {
            let (available, _device, current, max) = crate::read_backlight();
            if !available || max <= 0 || current < 0 {
                return Ok(Value::Null);
            }
            let base = (current as f64 / max as f64).clamp(0.0, 1.0);
            let next = (base + delta as f64 / 100.0).clamp(0.0, 1.0);
            crate::handle_command(
                ctx,
                routes,
                json!({"op": "brightness.set", "value": next}),
            );
            Ok(Value::Null)
        }
        Mapped::KeyboardBrightnessSet(value) => {
            crate::handle_command(
                ctx,
                routes,
                json!({"op": "keyboard_brightness.set", "value": value}),
            );
            Ok(Value::Null)
        }
        Mapped::KeyboardBrightnessStep(delta) => {
            crate::handle_command(
                ctx,
                routes,
                json!({"op": "keyboard_brightness.step", "delta": delta}),
            );
            Ok(Value::Null)
        }
        Mapped::PerfGet => Ok(Value::String(crate::perf::current_mode())),
        Mapped::IconThemeSet(name) => {
            apply_icon_theme(ctx, routes, &name);
            Ok(Value::Null)
        }
        Mapped::IconThemeCycle => {
            let current = current_icon_theme(ctx);
            let themes = crate::bar::settings_menu::scan_icon_themes();
            let next = if themes.is_empty() {
                current
            } else {
                let index = themes.iter().position(|(id, _)| id == &current);
                let next_index = match index {
                    Some(index) => (index + 1) % themes.len(),
                    None => 0,
                };
                themes[next_index].0.clone()
            };
            apply_icon_theme(ctx, routes, &next);
            Ok(Value::Null)
        }
        Mapped::IconThemeRescan => {
            let _ = crate::bar::settings_menu::scan_icon_themes();
            Ok(Value::Null)
        }
        Mapped::IconThemeState => {
            let current = current_icon_theme(ctx);
            let count = crate::bar::settings_menu::scan_icon_themes().len();
            Ok(Value::String(format!("current={current} themes={count}")))
        }
        Mapped::Calculator => {
            launch_detached("gnome-calculator")?;
            Ok(Value::Null)
        }
    }
}

pub(crate) fn dispatch(ctx: &Ctx, routes: &Routes, request: &IpcRequest) -> IpcReply {
    let mapped = match resolve(request) {
        Ok(mapped) => mapped,
        Err(error) => return IpcReply::error(error),
    };
    match execute(ctx, routes, mapped) {
        Ok(value) => IpcReply::value(value),
        Err(error) => IpcReply::error(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn request(target: &str, action: &str, args: &[&str]) -> IpcRequest {
        IpcRequest {
            target: target.to_string(),
            action: action.to_string(),
            args: args.iter().map(|value| value.to_string()).collect(),
        }
    }

    fn test_context() -> (Ctx, Routes, mpsc::Receiver<Value>, mpsc::Receiver<Value>) {
        let (audio_tx, audio_rx) = mpsc::channel();
        let (look_tx, look_rx) = mpsc::channel();
        let (idle_tx, _) = mpsc::channel();
        let (net_tx, _) = mpsc::channel();
        let (media_tx, _) = mpsc::channel();
        let (apps_tx, _) = mpsc::channel();
        let routes = Routes {
            audio: audio_tx,
            idle: idle_tx,
            look: look_tx,
            net: net_tx,
            media: media_tx,
            apps: apps_tx,
        };
        let ctx = Ctx {
            clients: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
            state: std::sync::Arc::new(std::sync::Mutex::new(crate::SharedState::default())),
            ui: std::sync::Arc::new(std::sync::Mutex::new(crate::ui_state::UiState::default())),
        };
        (ctx, routes, audio_rx, look_rx)
    }

    #[test]
    fn cli_request_requires_call() {
        let args = vec!["ipc".to_string(), "show".to_string()];
        assert!(IpcRequest::from_cli(&args).is_err());
        let args = vec![
            "ipc".to_string(),
            "call".to_string(),
            "bar".to_string(),
            "toggle".to_string(),
        ];
        assert_eq!(
            IpcRequest::from_cli(&args).unwrap(),
            request("bar", "toggle", &[])
        );
    }

    #[test]
    fn message_parses_scalar_arguments() {
        let message = json!({
            "target": "idle",
            "action": "setLock",
            "args": [120, "x", true],
        });
        let parsed = IpcRequest::from_message(&message).unwrap();
        assert_eq!(parsed.args, vec!["120", "x", "true"]);
        let bad = json!({"target": "bar", "action": "menu", "args": [null]});
        assert!(IpcRequest::from_message(&bad).is_err());
        let bad = json!({"target": "bar"});
        assert!(IpcRequest::from_message(&bad).is_err());
    }

    #[test]
    fn rejects_unknown_targets_actions_and_arity() {
        assert!(resolve(&request("nope", "toggle", &[])).is_err());
        assert!(resolve(&request("bar", "nope", &[])).is_err());
        assert!(resolve(&request("bar", "toggle", &["extra"])).is_err());
        assert!(resolve(&request("idle", "setLock", &[])).is_err());
        assert!(resolve(&request("lock", "setBlur", &["maybe"])).is_err());
    }

    #[test]
    fn coerces_booleans() {
        assert_eq!(
            resolve(&request("lock", "setBlur", &["true"])).unwrap(),
            bridge("lock", "setBlur", vec![json!(true)])
        );
        assert_eq!(
            resolve(&request("lock", "setBlur", &["0"])).unwrap(),
            bridge("lock", "setBlur", vec![json!(false)])
        );
        assert_eq!(
            resolve(&request("lock", "toggleBlur", &[])).unwrap(),
            bridge("lock", "toggleBlur", Vec::new())
        );
    }

    #[test]
    fn rounds_and_clamps_idle_values() {
        assert_eq!(
            resolve(&request("idle", "setLock", &["10.5"])).unwrap(),
            Mapped::Op(json!({"op": "idle.setLockTimeout", "value": 11}))
        );
        assert_eq!(
            resolve(&request("idle", "setScreenOff", &["9999"])).unwrap(),
            Mapped::Op(json!({"op": "idle.setScreenOffDelay", "value": 1800}))
        );
        assert_eq!(
            resolve(&request("idle", "setLockedScreenOff", &["-0.5"])).unwrap(),
            Mapped::Op(json!({"op": "idle.setLockedScreenOffDelay", "value": 0}))
        );
        assert_eq!(
            resolve(&request("idle", "setLockedScreenOff", &["-5"])).unwrap(),
            Mapped::Op(json!({"op": "idle.setLockedScreenOffDelay", "value": -1}))
        );
        assert_eq!(
            resolve(&request("idle", "setSuspend", &["4000"])).unwrap(),
            Mapped::Op(json!({"op": "idle.setSuspendTimeout", "value": 3600}))
        );
        assert!(resolve(&request("idle", "setLock", &["nope"])).is_err());
        assert!(resolve(&request("idle", "setLock", &["NaN"])).is_err());
    }

    #[test]
    fn maps_requests_to_ops_and_bridges() {
        assert_eq!(
            resolve(&request("clock", "toggle", &[])).unwrap(),
            Mapped::Op(json!({"op": "ui.clock.toggle", "screen": ""}))
        );
        assert_eq!(
            resolve(&request("bar", "menu", &["settings", "DP-1", "3"])).unwrap(),
            Mapped::BarMenu {
                section: "settings".to_string(),
                screen: "DP-1".to_string(),
                tab: 3,
            }
        );
        assert_eq!(
            resolve(&request("apps", "calculator", &[])).unwrap(),
            Mapped::Calculator
        );
        assert_eq!(
            resolve(&request("audio", "up", &[])).unwrap(),
            Mapped::AudioStep(5)
        );
        assert_eq!(
            resolve(&request("audio", "down", &[])).unwrap(),
            Mapped::AudioStep(-5)
        );
        assert_eq!(
            resolve(&request("audio", "mute", &[])).unwrap(),
            Mapped::Op(json!({"op": "audio.toggleMute"}))
        );
        assert_eq!(
            resolve(&request("brightness", "set", &["50"])).unwrap(),
            Mapped::BrightnessSet(0.5)
        );
        assert_eq!(
            resolve(&request("brightness", "up", &[])).unwrap(),
            Mapped::BrightnessStep(5)
        );
        assert_eq!(
            resolve(&request("brightness", "down", &[])).unwrap(),
            Mapped::BrightnessStep(-5)
        );
        assert_eq!(
            resolve(&request("keyboard-brightness", "set", &["50"])).unwrap(),
            Mapped::KeyboardBrightnessSet(0.5)
        );
        assert_eq!(
            resolve(&request("keyboard-brightness", "up", &[])).unwrap(),
            Mapped::KeyboardBrightnessStep(1)
        );
        assert_eq!(
            resolve(&request("keyboard-brightness", "down", &[])).unwrap(),
            Mapped::KeyboardBrightnessStep(-1)
        );
        assert_eq!(
            resolve(&request("perf", "set", &["power-saver"])).unwrap(),
            Mapped::Op(json!({"op": "perf.set", "mode": "power-saver"}))
        );
        assert_eq!(
            resolve(&request("perf", "get", &[])).unwrap(),
            Mapped::PerfGet
        );
        assert_eq!(
            resolve(&request("icontheme", "set", &["  adwaita  "])).unwrap(),
            Mapped::IconThemeSet("adwaita".to_string())
        );
        assert_eq!(
            resolve(&request("icontheme", "state", &[])).unwrap(),
            Mapped::IconThemeState
        );
        assert_eq!(
            resolve(&request("wallpaper", "openLock", &[])).unwrap(),
            bridge("wallpaper", "openLock", Vec::new())
        );
        assert_eq!(
            resolve(&request("avatar", "clear", &[])).unwrap(),
            Mapped::Op(json!({"op": "avatar.clear"}))
        );
        assert_eq!(
            resolve(&request("media", "playPause", &[])).unwrap(),
            Mapped::Op(json!({"op": "media.playPause"}))
        );
        assert_eq!(
            resolve(&request("launcher", "toggle", &[])).unwrap(),
            Mapped::Op(json!({"op": "ui.launcher.toggle"}))
        );
        assert_eq!(
            resolve(&request("launcher", "close", &[])).unwrap(),
            Mapped::Op(json!({"op": "ui.launcher.forceClose"}))
        );
        assert!(resolve(&request("launcher", "toggle", &["extra"])).is_err());
        assert!(resolve(&request("launcher", "close", &["extra"])).is_err());
    }

    #[test]
    fn dispatch_updates_ui_state_and_returns_queries() {
        let (ctx, routes, _audio_rx, _look_rx) = test_context();
        let reply = dispatch(&ctx, &routes, &request("perf", "get", &[]));
        assert_eq!(
            reply,
            IpcReply::value(Value::String(crate::perf::current_mode()))
        );
        let reply = dispatch(&ctx, &routes, &request("bar", "menu", &["clock", "DP-1", "0"]));
        assert_eq!(reply, IpcReply::ok());
        let snapshot = ctx
            .state
            .lock()
            .unwrap()
            .snapshots
            .get("ui_state")
            .cloned()
            .unwrap();
        assert_eq!(
            snapshot.get("clock_open").and_then(Value::as_bool),
            Some(true)
        );
        assert_eq!(
            snapshot.get("clock_screen").and_then(Value::as_str),
            Some("DP-1")
        );
        let reply = dispatch(
            &ctx,
            &routes,
            &request("bar", "menu", &["settings", "HDMI-A-1", "3"]),
        );
        assert_eq!(reply, IpcReply::ok());
        let reply = dispatch(&ctx, &routes, &request("settings", "open", &[]));
        assert_eq!(reply, IpcReply::ok());
        let snapshot = ctx
            .state
            .lock()
            .unwrap()
            .snapshots
            .get("ui_state")
            .cloned()
            .unwrap();
        assert_eq!(
            snapshot.get("settings_open").and_then(Value::as_bool),
            Some(true)
        );
        assert_eq!(
            snapshot.get("settings_start_tab").and_then(Value::as_i64),
            Some(3)
        );
        assert_eq!(
            snapshot.get("settings_screen").and_then(Value::as_str),
            Some("")
        );
        let reply = dispatch(&ctx, &routes, &request("nope", "toggle", &[]));
        assert!(!reply.ok);
    }

    #[test]
    fn replies_roundtrip_and_errors_surface() {
        let value = json!({"type": "ipc_reply", "ok": true, "value": "balanced"});
        assert_eq!(IpcReply::from_json(&value), Ok(json!("balanced")));
        let error = json!({"type": "ipc_reply", "ok": false, "error": "bad target"});
        assert_eq!(IpcReply::from_json(&error), Err("bad target".to_string()));
        let other = json!({"type": "perf", "mode": "balanced"});
        assert!(IpcReply::from_json(&other).is_err());
        let roundtrip = IpcReply::error("boom");
        assert_eq!(
            IpcReply::from_json(&roundtrip.to_json()),
            Err("boom".to_string())
        );
    }
}
