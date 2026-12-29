use std::env;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

fn spec(name: &str) -> Option<(&'static str, &'static str)> {
    match name {
        "lock" => Some(("lock", "lock")),
        "powermenu" => Some(("power", "toggle")),
        "bar" => Some(("bar", "toggle")),
        "emojipicker" => Some(("emoji", "toggle")),
        "launcher" => Some(("launcher", "toggle")),
        "settingsmenu" => Some(("settings", "toggle")),
        "quicksettings" => Some(("control", "toggle")),
        "clipboard" => Some(("clipboard", "toggle")),
        "clockmenu" => Some(("clock", "toggle")),
        "colorpicker" => Some(("colorpicker", "toggle")),
        "perfprofile" => Some(("perf", "cycle")),
        "playpause" => Some(("media", "playPause")),
        "calculator" => Some(("apps", "calculator")),
        _ => None,
    }
}

fn sharkshell() -> PathBuf {
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("sharkshell");
            if sibling.exists() {
                return sibling;
            }
        }
    }
    PathBuf::from("sharkshell")
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let invoked = args
        .first()
        .and_then(|a| a.rsplit('/').next())
        .unwrap_or("")
        .to_string();

    let (target, action, extra) = if let Some((t, a)) = spec(&invoked) {
        (t.to_string(), a.to_string(), args[1..].to_vec())
    } else if invoked == "sharkshellctl" && args.len() >= 3 {
        (args[1].clone(), args[2].clone(), args[3..].to_vec())
    } else {
        eprintln!(
            "sharkshellctl: unknown command {invoked:?}\n\
             usage: sharkshellctl <target> <action> [args...]"
        );
        std::process::exit(2);
    };

    let error = Command::new(sharkshell())
        .arg("ipc")
        .arg("call")
        .arg(&target)
        .arg(&action)
        .args(&extra)
        .exec();

    eprintln!("sharkshellctl: failed to exec sharkshell: {error}");
    std::process::exit(127);
}
