use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::{home, settings, Ctx};

const BROWSER_MIMES: &[&str] = &[
    "text/html",
    "text/xml",
    "application/xml",
    "x-scheme-handler/http",
    "x-scheme-handler/https",
    "x-scheme-handler/chrome",
    "x-scheme-handler/about",
    "x-scheme-handler/question",
    "x-scheme-handler/unknown",
    "application/x-extension-htm",
    "application/x-extension-html",
    "application/x-extension-shtml",
    "application/xhtml+xml",
    "application/xhtml_xml",
    "application/vnd.mozilla.xul+xml",
    "application/rdf+xml",
    "application/rss+xml",
    "application/x-extension-xhtml",
    "application/x-extension-xht",
];

const TERM_CANDIDATES: &[(&str, &[&str])] = &[
    ("xdg-terminal-exec", &["xdg-terminal-exec"]),
    ("kitty", &["kitty", "-e"]),
    ("alacritty", &["alacritty", "-e"]),
    ("foot", &["foot"]),
    ("wezterm", &["wezterm", "start", "--"]),
    ("gnome-terminal", &["gnome-terminal", "--"]),
    ("konsole", &["konsole", "-e"]),
    ("xfce4-terminal", &["xfce4-terminal", "-e"]),
    ("tilix", &["tilix", "-e"]),
    ("xterm", &["xterm", "-e"]),
];

#[derive(Clone)]
struct Entry {
    id: String,
    name: String,
    generic_name: String,
    comment: String,
    keywords: Vec<String>,
    icon: String,
    exec_string: String,
    terminal: bool,
    no_display: bool,
    categories: Vec<String>,
    mime_types: Vec<String>,
}

#[derive(Clone)]
struct ResultRow {
    entry: Entry,
    positions: Vec<usize>,
}

struct AppsState {
    entries: Vec<Entry>,
    desktop_sig: String,
    system_defaults: HashMap<String, String>,
    mime_text: String,
    mime_defaults: HashMap<String, String>,
    mime_stamp: Option<(u128, u64)>,
    settings_stamp: Option<(u128, u64)>,
    term_choice: String,
    terminal_cmd: Vec<String>,
    query: String,
    results: Vec<ResultRow>,
    pinned: Vec<String>,
    last_apps_publish: String,
    last_launcher_publish: String,
}

fn file_stamp(path: &Path) -> Option<(u128, u64)> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    Some((mtime, meta.len()))
}

fn is_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

fn contains_word(hay: &str, needle: &str) -> bool {
    if needle.is_empty() || hay.len() < needle.len() {
        return false;
    }
    let mut start = 0;
    while start <= hay.len() {
        let rel = match hay[start..].find(needle) {
            Some(rel) => rel,
            None => return false,
        };
        let idx = start + rel;
        let before = hay[..idx].chars().next_back();
        let after = hay[idx + needle.len()..].chars().next();
        let before_ok = before.map(|ch| !is_word_char(ch)).unwrap_or(true);
        let after_ok = after.map(|ch| !is_word_char(ch)).unwrap_or(true);
        if before_ok && after_ok {
            return true;
        }
        let mut next = idx + needle.len().max(1);
        while next < hay.len() && !hay.is_char_boundary(next) {
            next += 1;
        }
        if next >= hay.len() {
            return false;
        }
        start = next;
    }
    false
}

fn matches_any(hay: &str, patterns: &[(&str, bool)]) -> bool {
    patterns.iter().any(|(pattern, word)| {
        if *word {
            contains_word(hay, pattern)
        } else {
            hay.contains(pattern)
        }
    })
}

fn is_chrome_shortcut(id: &str) -> bool {
    id.starts_with("chrome-")
        && id.ends_with(".desktop")
        && id.len() > "chrome-.desktop".len()
}

fn has_list_value(list: &[String], target: &str) -> bool {
    list.iter().any(|item| item.eq_ignore_ascii_case(target))
}

fn has_mime(entry: &Entry, mime: &str) -> bool {
    entry
        .mime_types
        .iter()
        .any(|item| item.eq_ignore_ascii_case(mime))
}

fn category_matches(entry: &Entry, cat: &str) -> bool {
    let id = entry.id.to_lowercase();
    let name = entry.name.to_lowercase();
    match cat {
        "browser" => {
            if is_chrome_shortcut(&id) {
                return false;
            }
            let id_patterns: &[(&str, bool)] = &[
                ("firefox", false),
                ("librewolf", false),
                ("floorp", false),
                ("waterfox", false),
                ("mercury", false),
                ("palemoon", false),
                ("chrome", false),
                ("chromium", false),
                ("helium", true),
                ("zen", true),
                ("brave", false),
                ("vivaldi", false),
                ("edge", false),
                ("opera", false),
                ("qutebrowser", false),
                ("falkon", false),
                ("epiphany", false),
                ("konqueror", false),
                ("ladybird", false),
                ("nyxt", false),
                ("seamonkey", false),
                ("dillo", false),
            ];
            let name_patterns: &[(&str, bool)] = &[
                ("browser", false),
                ("firefox", false),
                ("chrome", false),
                ("chromium", false),
                ("zen", true),
                ("helium", false),
                ("brave", false),
                ("vivaldi", false),
                ("edge", false),
                ("opera", false),
            ];
            matches_any(&id, id_patterns)
                || matches_any(&name, name_patterns)
                || has_list_value(&entry.categories, "WebBrowser")
                || has_mime(entry, "text/html")
                || has_mime(entry, "x-scheme-handler/http")
                || has_mime(entry, "x-scheme-handler/https")
        }
        "files" => {
            if id.contains("baobab") || id.contains("gnome-disk-utility") {
                return false;
            }
            let id_patterns: &[(&str, bool)] = &[
                ("nautilus", false),
                ("dolphin", false),
                ("thunar", false),
                ("nemo", false),
                ("pcmanfm", false),
                ("caja", false),
                ("konqueror", false),
                ("krusader", false),
                ("sunflower", false),
                ("doublecmd", false),
                ("spacefm", false),
                ("ranger", true),
                ("yazi", true),
                ("lf", true),
                ("nnn", true),
                ("vifm", false),
            ];
            matches_any(&id, id_patterns)
                || name.contains("file manager")
                || name.trim() == "files"
                || has_list_value(&entry.categories, "FileManager")
                || has_mime(entry, "inode/directory")
        }
        "mail" => {
            let id_patterns: &[(&str, bool)] = &[
                ("thunderbird", false),
                ("betterbird", false),
                ("evolution", false),
                ("geary", false),
                ("mailspring", false),
                ("kmail", false),
                ("clawsmail", false),
                ("sylpheed", false),
                ("neomutt", false),
                ("mutt", true),
                ("aerc", false),
                ("alpine", false),
            ];
            matches_any(&id, id_patterns)
                || name.contains("mail")
                || name.contains("e-mail")
                || name.contains("email")
                || has_list_value(&entry.categories, "Email")
                || has_list_value(&entry.categories, "EmailClient")
                || has_mime(entry, "x-scheme-handler/mailto")
                || has_mime(entry, "message/rfc822")
        }
        "terminal" => {
            let id_patterns: &[(&str, bool)] = &[
                ("kitty", false),
                ("alacritty", false),
                ("foot", true),
                ("wezterm", false),
                ("gnome-terminal", false),
                ("konsole", false),
                ("xfce4-terminal", false),
                ("tilix", false),
                ("xterm", true),
                ("st", true),
                ("terminator", false),
                ("terminology", false),
                ("hyper", false),
                ("tabby", false),
                ("prompt", false),
                ("console", false),
                ("ptyxis", false),
                ("blackbox", false),
                ("ghostty", false),
                ("rio", true),
                ("cool-retro-term", false),
            ];
            matches_any(&id, id_patterns)
                || name.contains("terminal")
                || name.contains("console")
                || has_list_value(&entry.categories, "TerminalEmulator")
        }
        _ => false,
    }
}

fn sort_entries_by_name(entries: &mut Vec<&Entry>) {
    entries.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
}

fn category_entries<'a>(entries: &'a [Entry], cat: &str) -> Vec<&'a Entry> {
    let mut out: Vec<&Entry> = entries
        .iter()
        .filter(|entry| !entry.no_display && category_matches(entry, cat))
        .collect();
    sort_entries_by_name(&mut out);
    out
}

fn data_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let data_home = env::var_os("XDG_DATA_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".local/share"));
    dirs.push(data_home.join("applications"));
    let raw = env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".to_string());
    for part in raw.split(':') {
        if part.is_empty() {
            continue;
        }
        dirs.push(PathBuf::from(part).join("applications"));
    }
    dirs.push(
        home()
            .join(".local/share/flatpak/exports/share")
            .join("applications"),
    );
    dirs.push(PathBuf::from("/var/lib/flatpak/exports/share/applications"));
    let mut seen = HashSet::new();
    dirs.into_iter()
        .filter(|dir| seen.insert(dir.clone()))
        .collect()
}

fn collect_watch_dirs(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 8 {
        return;
    }
    out.push(dir.to_path_buf());
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<PathBuf> = read_dir.flatten().map(|entry| entry.path()).collect();
    children.sort();
    for path in children {
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("");
        if name.starts_with('.') {
            continue;
        }
        if fs::metadata(&path).map(|meta| meta.is_dir()).unwrap_or(false) {
            collect_watch_dirs(&path, depth + 1, out);
        }
    }
}

fn register_desktop_watches(watch: &mut crate::file_watch::WatchSink) {
    let mut dirs = Vec::new();
    for dir in data_dirs() {
        collect_watch_dirs(&dir, 0, &mut dirs);
    }
    for dir in dirs {
        watch.add_dir(&dir);
    }
}

fn register_config_watches(watch: &mut crate::file_watch::WatchSink) {
    watch.add_file(&mimeapps_path());
    watch.add_file(&settings::settings_path());
}

fn spawn_watch_forwarder(
    rx: mpsc::Receiver<()>,
    tx: mpsc::Sender<Value>,
    op: &'static str,
) {
    thread::spawn(move || {
        while rx.recv().is_ok() {
            while rx.try_recv().is_ok() {}
            if tx.send(json!({ "op": op })).is_err() {
                break;
            }
        }
    });
}

fn collect_desktop_files(
    dir: &Path,
    prefix: &str,
    depth: usize,
    out: &mut Vec<(String, PathBuf)>,
) {
    if depth > 8 {
        return;
    }
    let read_dir = match fs::read_dir(dir) {
        Ok(read_dir) => read_dir,
        Err(_) => return,
    };
    let mut children: Vec<PathBuf> = read_dir
        .flatten()
        .map(|entry| entry.path())
        .collect();
    children.sort();
    for path in children {
        let name = match path.file_name().and_then(|name| name.to_str()) {
            Some(name) if !name.starts_with('.') => name.to_string(),
            _ => continue,
        };
        let meta = match fs::metadata(&path) {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{}-{}", prefix, name)
        };
        if meta.is_dir() {
            collect_desktop_files(&path, &rel, depth + 1, out);
            continue;
        }
        if !meta.is_file() || !name.ends_with(".desktop") {
            continue;
        }
        out.push((rel, path));
    }
}

fn scan_desktop_files() -> (Vec<(String, PathBuf)>, String) {
    let mut seen: HashSet<String> = HashSet::new();
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    for dir in data_dirs() {
        let mut local = Vec::new();
        collect_desktop_files(&dir, "", 0, &mut local);
        local.sort_by(|a, b| a.1.cmp(&b.1));
        for (id, path) in local {
            if seen.insert(id.clone()) {
                files.push((id, path));
            }
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut sig = String::new();
    for (id, path) in &files {
        sig.push_str(id);
        sig.push('|');
        sig.push_str(&path.to_string_lossy());
        sig.push('|');
        if let Ok(meta) = fs::metadata(path) {
            sig.push_str(&meta.len().to_string());
            sig.push(':');
            if let Ok(modified) = meta.modified() {
                if let Ok(duration) = modified.duration_since(UNIX_EPOCH) {
                    sig.push_str(&duration.as_secs().to_string());
                    sig.push('.');
                    sig.push_str(&duration.subsec_nanos().to_string());
                }
            }
        }
        sig.push(';');
    }
    (files, sig)
}

fn parse_desktop_entry(id: &str, path: &Path) -> Option<Entry> {
    let text = fs::read_to_string(path).ok()?;
    let mut section = String::new();
    let mut entry = Entry {
        id: id.to_string(),
        name: String::new(),
        generic_name: String::new(),
        comment: String::new(),
        keywords: Vec::new(),
        icon: String::new(),
        exec_string: String::new(),
        terminal: false,
        no_display: false,
        categories: Vec::new(),
        mime_types: Vec::new(),
    };
    let mut type_value = String::new();
    let mut hidden = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            section = line
                .trim_start_matches('[')
                .trim_end_matches(']')
                .to_string();
            continue;
        }
        if section != "Desktop Entry" {
            continue;
        }
        let (key, value) = match line.split_once('=') {
            Some(pair) => pair,
            None => continue,
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "Type" => type_value = value.to_string(),
            "Name" => {
                if entry.name.is_empty() {
                    entry.name = value.to_string()
                }
            }
            "GenericName" => {
                if entry.generic_name.is_empty() {
                    entry.generic_name = value.to_string()
                }
            }
            "Comment" => {
                if entry.comment.is_empty() {
                    entry.comment = value.to_string()
                }
            }
            "Keywords" => {
                if entry.keywords.is_empty() {
                    entry.keywords = value
                        .split(';')
                        .map(str::trim)
                        .filter(|part| !part.is_empty())
                        .map(String::from)
                        .collect();
                }
            }
            "Icon" => {
                if entry.icon.is_empty() {
                    entry.icon = value.to_string()
                }
            }
            "Exec" => {
                if entry.exec_string.is_empty() {
                    entry.exec_string = value.to_string()
                }
            }
            "Categories" => {
                if entry.categories.is_empty() {
                    entry.categories = value
                        .split(';')
                        .map(str::trim)
                        .filter(|part| !part.is_empty())
                        .map(String::from)
                        .collect();
                }
            }
            "MimeType" => {
                if entry.mime_types.is_empty() {
                    entry.mime_types = value
                        .split(';')
                        .map(str::trim)
                        .filter(|part| !part.is_empty())
                        .map(String::from)
                        .collect();
                }
            }
            "NoDisplay" => entry.no_display = value.eq_ignore_ascii_case("true"),
            "Hidden" => hidden = value.eq_ignore_ascii_case("true"),
            "Terminal" => entry.terminal = value.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }
    if hidden {
        return None;
    }
    if !type_value.is_empty() && !type_value.eq_ignore_ascii_case("Application") {
        return None;
    }
    if entry.name.is_empty() {
        entry.name = id.strip_suffix(".desktop").unwrap_or(id).to_string();
    }
    Some(entry)
}

fn parse_entries(files: &[(String, PathBuf)]) -> Vec<Entry> {
    let mut entries = Vec::new();
    for (id, path) in files {
        if let Some(entry) = parse_desktop_entry(id, path) {
            entries.push(entry);
        }
    }
    entries
}

fn config_dir() -> PathBuf {
    home().join(".config")
}

fn mimeapps_path() -> PathBuf {
    config_dir().join("mimeapps.list")
}

fn xdg_terms_path() -> PathBuf {
    config_dir().join("xdg-terminals.list")
}

fn kdeglobals_path() -> PathBuf {
    config_dir().join("kdeglobals")
}

fn write_file(path: &Path, text: &str) -> bool {
    if let Ok(existing) = fs::read_to_string(path) {
        if existing == text {
            return false;
        }
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(path, text).is_ok()
}

fn parse_mimeapps(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut in_defaults = false;
    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('[') {
            in_defaults = trimmed == "[Default Applications]";
            continue;
        }
        if !in_defaults || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        let (key, value) = match raw.split_once('=') {
            Some(pair) => pair,
            None => continue,
        };
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        let val = value.split(';').next().unwrap_or("").trim();
        if !val.is_empty() && !out.contains_key(key) {
            out.insert(key.to_string(), val.to_string());
        }
    }
    out
}

fn serialize_mimeapps(cur: &str, updates: &[(String, String)]) -> String {
    let mut lines: Vec<String> = if cur.is_empty() {
        Vec::new()
    } else {
        cur.split('\n').map(String::from).collect()
    };
    let header = lines
        .iter()
        .position(|line| line.trim() == "[Default Applications]");
    match header {
        None => {
            if lines
                .last()
                .map(|line| !line.trim().is_empty())
                .unwrap_or(false)
            {
                lines.push(String::new());
            }
            lines.push("[Default Applications]".to_string());
            for (key, value) in updates {
                lines.push(format!("{}={};", key, value));
            }
            lines.push(String::new());
            lines.join("\n")
        }
        Some(header_idx) => {
            let mut seen: HashSet<String> = HashSet::new();
            let mut idx = header_idx + 1;
            while idx < lines.len() {
                let trimmed = lines[idx].trim().to_string();
                if !trimmed.is_empty() && trimmed.starts_with('[') {
                    break;
                }
                if trimmed.is_empty()
                    || trimmed.starts_with('#')
                    || trimmed.starts_with(';')
                {
                    idx += 1;
                    continue;
                }
                if let Some((raw_key, _)) = lines[idx].split_once('=') {
                    let key = raw_key.trim().to_string();
                    if !seen.contains(&key) {
                        if let Some((_, value)) =
                            updates.iter().find(|(update_key, _)| *update_key == key)
                        {
                            lines[idx] = format!("{}={};", key, value);
                            seen.insert(key);
                        }
                    }
                }
                idx += 1;
            }
            let missing: Vec<String> = updates
                .iter()
                .filter(|(key, _)| !seen.contains(key))
                .map(|(key, value)| format!("{}={};", key, value))
                .collect();
            if !missing.is_empty() {
                lines.splice(idx..idx, missing);
            }
            let mut out = lines.join("\n");
            while out.ends_with('\n') {
                out.pop();
            }
            out.push('\n');
            out
        }
    }
}

fn set_mime_default_files(id: &str, mimes: &[&str]) -> bool {
    if id.is_empty() || mimes.is_empty() {
        return false;
    }
    let path = mimeapps_path();
    let current = fs::read_to_string(&path).unwrap_or_default();
    let updates: Vec<(String, String)> = mimes
        .iter()
        .map(|mime| (mime.to_string(), id.to_string()))
        .collect();
    let text = serialize_mimeapps(&current, &updates);
    let changed = write_file(&path, &text);
    let _ = Command::new("xdg-mime")
        .arg("default")
        .arg(id)
        .args(mimes)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    changed
}

fn unset_mime_default_files(mimes: &[&str]) -> bool {
    if mimes.is_empty() {
        return false;
    }
    let path = mimeapps_path();
    let current = fs::read_to_string(&path).unwrap_or_default();
    if current.is_empty() {
        return false;
    }
    let mut out: Vec<String> = Vec::new();
    let mut in_defaults = false;
    let mut removed = false;
    for line in current.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_defaults = trimmed == "[Default Applications]";
            out.push(line.to_string());
            continue;
        }
        if in_defaults
            && !trimmed.is_empty()
            && !trimmed.starts_with('#')
            && !trimmed.starts_with(';')
        {
            if let Some((raw_key, _)) = line.split_once('=') {
                let key = raw_key.trim();
                if mimes.iter().any(|mime| *mime == key) {
                    removed = true;
                    continue;
                }
            }
        }
        out.push(line.to_string());
    }
    if !removed {
        return false;
    }
    let mut text = out.join("\n");
    if current.ends_with('\n') {
        text.push('\n');
    }
    write_file(&path, &text)
}

fn write_kde_browser(id: &str) {
    let path = kdeglobals_path();
    let current = fs::read_to_string(&path).unwrap_or_default();
    let lines: Vec<String> = if current.is_empty() {
        Vec::new()
    } else {
        current.lines().map(String::from).collect()
    };
    let mut out: Vec<String> = Vec::new();
    let mut section: Option<String> = None;
    let mut done = false;
    for line in &lines {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            if section.as_deref() == Some("General") && !done {
                out.push(format!("BrowserApplication={}", id));
                done = true;
            }
            let name = trimmed
                .trim_matches('[')
                .trim_matches(']')
                .trim()
                .to_string();
            section = Some(name);
        } else if section.as_deref() == Some("General")
            && trimmed.starts_with("BrowserApplication=")
        {
            if !done {
                out.push(format!("BrowserApplication={}", id));
                done = true;
            }
            continue;
        }
        out.push(line.clone());
    }
    if section.as_deref() == Some("General") && !done {
        out.push(format!("BrowserApplication={}", id));
        done = true;
    }
    if !done {
        if out.last().map(|line| !line.is_empty()).unwrap_or(false) {
            out.push(String::new());
        }
        out.push("[General]".to_string());
        out.push(format!("BrowserApplication={}", id));
    }
    let text = out.join("\n") + "\n";
    write_file(&path, &text);
}

fn clear_kde_browser() {
    let path = kdeglobals_path();
    let current = fs::read_to_string(&path).unwrap_or_default();
    if current.is_empty() {
        return;
    }
    let mut out: Vec<String> = Vec::new();
    let mut section: Option<String> = None;
    let mut removed = false;
    for line in current.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            let name = trimmed
                .trim_matches('[')
                .trim_matches(']')
                .trim()
                .to_string();
            section = Some(name);
        } else if section.as_deref() == Some("General")
            && trimmed.starts_with("BrowserApplication=")
        {
            removed = true;
            continue;
        }
        out.push(line.to_string());
    }
    if !removed {
        return;
    }
    let mut text = out.join("\n");
    if current.ends_with('\n') {
        text.push('\n');
    }
    write_file(&path, &text);
}

fn query_system_defaults() -> HashMap<String, String> {
    let keys = [
        "x-scheme-handler/http",
        "inode/directory",
        "x-scheme-handler/mailto",
    ];
    let mut map = HashMap::new();
    for key in keys {
        let output = Command::new("xdg-mime")
            .args(["query", "default", key])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        if let Ok(output) = output {
            if output.status.success() {
                let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if !value.is_empty() {
                    map.insert(key.to_string(), value);
                }
            }
        }
    }
    map
}

fn read_term_choice() -> Option<String> {
    let doc = settings::try_load()?;
    Some(
        settings::get_str(&doc, "apps", "defaultTerminal")
            .unwrap_or("")
            .trim()
            .to_string(),
    )
}

fn write_term_choice(id: &str) {
    settings::set_str("apps", "defaultTerminal", id);
    let text = format!("{}\n", id);
    write_file(&xdg_terms_path(), &text);
}

fn load_pinned() -> Vec<String> {
    let doc = settings::load();
    settings::get_array(&doc, "apps", "launcherPinned")
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

fn save_pinned(pins: &[String]) {
    settings::set_value("apps", "launcherPinned", json!(pins));
}

fn find_entry<'a>(entries: &'a [Entry], id: &str) -> Option<&'a Entry> {
    if id.is_empty() {
        return None;
    }
    entries
        .iter()
        .find(|entry| !entry.no_display && entry.id == id)
}

fn has_entry(entries: &[Entry], id: &str) -> bool {
    if id.is_empty() {
        return false;
    }
    find_entry(entries, id).is_some()
        || find_entry(entries, id.strip_suffix(".desktop").unwrap_or(id)).is_some()
}

fn full_id(entries: &[Entry], id: &str) -> String {
    if id.is_empty() || id.ends_with(".desktop") {
        return id.to_string();
    }
    let candidate = format!("{}.desktop", id);
    if find_entry(entries, &candidate).is_some() {
        candidate
    } else {
        id.to_string()
    }
}

fn effective_default(
    entries: &[Entry],
    mime_defaults: &HashMap<String, String>,
    system_defaults: &HashMap<String, String>,
    key: &str,
) -> String {
    let value = mime_defaults.get(key).cloned().unwrap_or_default();
    if !value.is_empty() {
        let full = full_id(entries, &value);
        if has_entry(entries, &full) {
            return full;
        }
    }
    if let Some(system) = system_defaults.get(key) {
        if !system.is_empty() {
            return full_id(entries, system);
        }
    }
    value
}

fn display_name(entries: &[Entry], id: &str) -> String {
    if id.is_empty() {
        return String::new();
    }
    if let Some(entry) = find_entry(entries, id)
        .or_else(|| find_entry(entries, &full_id(entries, id)))
    {
        if !entry.name.is_empty() {
            return entry.name.clone();
        }
    }
    id.strip_suffix(".desktop").unwrap_or(id).to_string()
}

fn closest_ids(stem: &str, ids: &[String]) -> Vec<String> {
    let lower = stem.strip_suffix(".desktop").unwrap_or(stem).to_lowercase();
    if lower.is_empty() {
        return Vec::new();
    }
    let mut hit: Vec<String> = ids
        .iter()
        .filter(|id| id.to_lowercase().contains(&lower))
        .cloned()
        .collect();
    hit.sort_by_key(|id| id.len());
    hit
}

fn preferred_file_manager_ids(ids: &[String]) -> String {
    if ids.is_empty() {
        return String::new();
    }
    let exact = [
        "org.gnome.nautilus.desktop",
        "org.kde.dolphin.desktop",
    ];
    let substrings = [
        "nautilus",
        "dolphin",
        "nemo",
        "thunar",
        "caja",
        "pcmanfm",
        "krusader",
        "spacefm",
    ];
    for target in exact {
        if let Some(id) = ids
            .iter()
            .find(|id| id.eq_ignore_ascii_case(target))
        {
            return id.clone();
        }
    }
    for needle in substrings {
        if let Some(id) = ids
            .iter()
            .find(|id| id.to_lowercase().contains(needle))
        {
            return id.clone();
        }
    }
    ids[0].clone()
}

fn compute_heal_actions(
    entries: &[Entry],
    mime_defaults: &HashMap<String, String>,
    system_defaults: &HashMap<String, String>,
    term_choice: &str,
) -> Vec<(String, String)> {
    let mut actions = Vec::new();
    let raw_b = mime_defaults
        .get("x-scheme-handler/http")
        .cloned()
        .unwrap_or_default();
    let b = full_id(
        entries,
        &effective_default(
            entries,
            mime_defaults,
            system_defaults,
            "x-scheme-handler/http",
        ),
    );
    if !b.is_empty() && !has_entry(entries, &b) {
        let ids: Vec<String> = category_entries(entries, "browser")
            .iter()
            .map(|entry| entry.id.clone())
            .collect();
        let hits = closest_ids(&b, &ids);
        if hits.len() == 1 {
            actions.push(("browser".to_string(), hits[0].clone()));
        }
    } else if !raw_b.is_empty() && !b.is_empty() {
        let synced = BROWSER_MIMES.iter().all(|mime| {
            let value = mime_defaults.get(*mime).cloned().unwrap_or_default();
            full_id(entries, &value) == b
        });
        if !synced || b != raw_b {
            actions.push(("browser".to_string(), b));
        }
    }

    let raw_f = mime_defaults
        .get("inode/directory")
        .cloned()
        .unwrap_or_default();
    let f = full_id(
        entries,
        &effective_default(
            entries,
            mime_defaults,
            system_defaults,
            "inode/directory",
        ),
    );
    let file_ids: Vec<String> = category_entries(entries, "files")
        .iter()
        .map(|entry| entry.id.clone())
        .collect();
    if !f.is_empty() && !has_entry(entries, &f) {
        let hits = closest_ids(&f, &file_ids);
        if hits.len() == 1 {
            actions.push(("files".to_string(), hits[0].clone()));
        } else {
            let preferred = preferred_file_manager_ids(&file_ids);
            if !preferred.is_empty() {
                actions.push(("files".to_string(), preferred));
            }
        }
    } else if f.is_empty()
        || !file_ids
            .iter()
            .any(|id| id == &full_id(entries, &f))
    {
        let preferred = preferred_file_manager_ids(&file_ids);
        if !preferred.is_empty() && preferred != f {
            actions.push(("files".to_string(), preferred));
        }
    } else if f != raw_f {
        actions.push(("files".to_string(), f));
    }

    let raw_m = mime_defaults
        .get("x-scheme-handler/mailto")
        .cloned()
        .unwrap_or_default();
    let m = full_id(
        entries,
        &effective_default(
            entries,
            mime_defaults,
            system_defaults,
            "x-scheme-handler/mailto",
        ),
    );
    if !m.is_empty() && !has_entry(entries, &m) {
        let ids: Vec<String> = category_entries(entries, "mail")
            .iter()
            .map(|entry| entry.id.clone())
            .collect();
        let hits = closest_ids(&m, &ids);
        if hits.len() == 1 {
            actions.push(("mail".to_string(), hits[0].clone()));
        }
    } else if !raw_m.is_empty() && !m.is_empty() && m != raw_m {
        actions.push(("mail".to_string(), m));
    }

    let t = full_id(entries, term_choice);
    if !t.is_empty() && t != term_choice {
        actions.push(("terminal".to_string(), t));
    }
    actions
}

fn reload_mime(state: &mut AppsState) {
    state.mime_text = fs::read_to_string(mimeapps_path()).unwrap_or_default();
    state.mime_defaults = parse_mimeapps(&state.mime_text);
}

fn set_terminal(state: &mut AppsState, id: &str) {
    state.term_choice = id.to_string();
    write_term_choice(id);
}

fn apply_direct_action(state: &mut AppsState, cat: &str, id: &str) {
    match cat {
        "browser" => {
            set_mime_default_files(id, BROWSER_MIMES);
            write_kde_browser(id);
            reload_mime(state);
        }
        "files" => {
            set_mime_default_files(id, &["inode/directory"]);
            reload_mime(state);
        }
        "mail" => {
            set_mime_default_files(id, &["x-scheme-handler/mailto"]);
            reload_mime(state);
        }
        "terminal" => set_terminal(state, id),
        _ => {}
    }
}

fn reset_direct_action(state: &mut AppsState, cat: &str) {
    match cat {
        "browser" => {
            unset_mime_default_files(BROWSER_MIMES);
            clear_kde_browser();
            reload_mime(state);
        }
        "files" => {
            unset_mime_default_files(&["inode/directory"]);
            reload_mime(state);
        }
        "mail" => {
            unset_mime_default_files(&["x-scheme-handler/mailto"]);
            reload_mime(state);
        }
        "terminal" => {
            state.term_choice.clear();
            write_term_choice("");
            state.terminal_cmd.clear();
        }
        _ => {}
    }
}

fn bin_from_exec(exec: &str) -> String {
    for raw in exec.trim().split_whitespace() {
        let token = raw.trim_matches('"').trim_matches('\'');
        if token.is_empty()
            || token == "env"
            || token.contains('=')
            || token.starts_with('%')
        {
            continue;
        }
        let bin = token.rsplit('/').next().unwrap_or(token);
        let mut out = String::new();
        let mut chars = bin.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '%'
                && chars
                    .peek()
                    .map(|next| next.is_ascii_alphabetic())
                    .unwrap_or(false)
            {
                chars.next();
                continue;
            }
            out.push(ch);
        }
        return out;
    }
    String::new()
}

fn term_cmd_for_bin(bin: &str) -> Vec<String> {
    match bin {
        "foot" => vec!["foot".to_string()],
        "wezterm" => vec![
            "wezterm".to_string(),
            "start".to_string(),
            "--".to_string(),
        ],
        "gnome-terminal" => vec!["gnome-terminal".to_string(), "--".to_string()],
        "xdg-terminal-exec" => vec!["xdg-terminal-exec".to_string()],
        _ => vec![bin.to_string(), "-e".to_string()],
    }
}

fn which_bin(bin: &str) -> bool {
    if bin.is_empty() {
        return false;
    }
    let check = |path: PathBuf| -> bool {
        match fs::metadata(&path) {
            Ok(meta) => meta.is_file() && meta.permissions().mode() & 0o111 != 0,
            Err(_) => false,
        }
    };
    if bin.contains('/') {
        return check(PathBuf::from(bin));
    }
    env::var_os("PATH")
        .map(|paths| env::split_paths(&paths).any(|dir| check(dir.join(bin))))
        .unwrap_or(false)
}

fn resolve_terminal_cmd(entries: &[Entry], term_choice: &str) -> Vec<String> {
    if !term_choice.is_empty() {
        let bin = match find_entry(entries, &full_id(entries, term_choice)) {
            Some(entry) if !entry.exec_string.is_empty() => bin_from_exec(&entry.exec_string),
            _ => term_choice
                .strip_suffix(".desktop")
                .unwrap_or(term_choice)
                .to_string(),
        };
        if !bin.is_empty() {
            return term_cmd_for_bin(&bin);
        }
    }
    if let Ok(term) = env::var("TERMINAL") {
        if let Some(first) = term.trim().split_whitespace().next() {
            if !first.is_empty() {
                return term_cmd_for_bin(first);
            }
        }
    }
    for (bin, cmd) in TERM_CANDIDATES {
        if which_bin(bin) {
            return cmd.iter().map(|part| part.to_string()).collect();
        }
    }
    Vec::new()
}

fn reload_config(state: &mut AppsState, force: bool) -> bool {
    let mime_stamp = file_stamp(&mimeapps_path());
    let settings_stamp = file_stamp(&settings::settings_path());
    if !force && mime_stamp == state.mime_stamp && settings_stamp == state.settings_stamp {
        return false;
    }
    let reload_mime_file = force || mime_stamp != state.mime_stamp;
    let reload_term_file = force || settings_stamp != state.settings_stamp;
    let mut changed = false;
    if reload_mime_file {
        let new_mime = fs::read_to_string(mimeapps_path()).unwrap_or_default();
        if new_mime != state.mime_text {
            state.mime_text = new_mime;
            state.mime_defaults = parse_mimeapps(&state.mime_text);
            changed = true;
        }
    }
    if reload_term_file {
        if let Some(new_term) = read_term_choice() {
            if new_term != state.term_choice {
                state.term_choice = new_term;
                changed = true;
            }
        }
    }
    if !force && !changed {
        state.mime_stamp = mime_stamp;
        state.settings_stamp = settings_stamp;
        return false;
    }
    let actions = compute_heal_actions(
        &state.entries,
        &state.mime_defaults,
        &state.system_defaults,
        &state.term_choice,
    );
    if !actions.is_empty() {
        for (cat, id) in actions {
            apply_direct_action(state, &cat, &id);
        }
        changed = true;
    }
    let new_terminal = resolve_terminal_cmd(&state.entries, &state.term_choice);
    if new_terminal != state.terminal_cmd {
        state.terminal_cmd = new_terminal;
        changed = true;
    }
    state.mime_stamp = file_stamp(&mimeapps_path());
    state.settings_stamp = file_stamp(&settings::settings_path());
    changed
}

fn parse_exec_tokens(exec: &str) -> Vec<String> {
    let chars: Vec<char> = exec.chars().collect();
    let mut tokens = Vec::new();
    let mut idx = 0;
    while idx < chars.len() {
        while idx < chars.len() && chars[idx].is_whitespace() {
            idx += 1;
        }
        if idx >= chars.len() {
            break;
        }
        let mut token = String::new();
        if chars[idx] == '"' {
            idx += 1;
            while idx < chars.len() && chars[idx] != '"' {
                if chars[idx] == '\\' && idx + 1 < chars.len() {
                    idx += 1;
                }
                token.push(chars[idx]);
                idx += 1;
            }
            if idx < chars.len() && chars[idx] == '"' {
                idx += 1;
            }
        } else if chars[idx] == '\'' {
            idx += 1;
            while idx < chars.len() && chars[idx] != '\'' {
                token.push(chars[idx]);
                idx += 1;
            }
            if idx < chars.len() && chars[idx] == '\'' {
                idx += 1;
            }
        } else {
            while idx < chars.len() && !chars[idx].is_whitespace() {
                if chars[idx] == '\\' && idx + 1 < chars.len() {
                    idx += 1;
                }
                token.push(chars[idx]);
                idx += 1;
            }
        }
        tokens.push(token);
    }
    tokens
}

fn expand_field_codes(token: &str) -> String {
    let chars: Vec<char> = token.chars().collect();
    let mut out = String::new();
    let mut idx = 0;
    while idx < chars.len() {
        if chars[idx] == '%' && idx + 1 < chars.len() {
            let next = chars[idx + 1];
            if next == '%' {
                out.push('%');
                idx += 2;
                continue;
            }
            if matches!(
                next,
                'f' | 'F' | 'u' | 'U' | 'i' | 'c' | 'k' | 'd' | 'D' | 'n' | 'N' | 'v' | 'm'
            ) {
                idx += 2;
                continue;
            }
        }
        out.push(chars[idx]);
        idx += 1;
    }
    out
}

fn parse_exec_argv(exec: &str) -> Vec<String> {
    parse_exec_tokens(exec)
        .into_iter()
        .map(|token| expand_field_codes(&token))
        .filter(|token| !token.is_empty())
        .collect()
}

fn expand_exec_string(exec: &str) -> String {
    parse_exec_tokens(exec)
        .into_iter()
        .map(|token| expand_field_codes(&token))
        .filter(|token| !token.is_empty())
        .collect::<Vec<String>>()
        .join(" ")
        .trim()
        .to_string()
}

fn spawn_detached(program: &str, args: &[String]) -> bool {
    if program.is_empty() {
        return false;
    }
    let executable = match std::env::current_exe() {
        Ok(path) => path,
        Err(_) => return false,
    };
    let mut command = Command::new(executable);
    command
        .arg0("sharkshelld")
        .arg("spawn-detached")
        .arg("--")
        .arg(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    match command.status() {
        Ok(status) => status.success(),
        Err(_) => false,
    }
}

fn launch_entry(entry: &Entry, terminal_cmd: &[String]) {
    let expanded = expand_exec_string(&entry.exec_string);
    let argv = parse_exec_argv(&entry.exec_string);
    if entry.terminal {
        let base: Vec<String> = if terminal_cmd.is_empty() {
            vec!["kitty".to_string(), "-e".to_string()]
        } else {
            terminal_cmd.to_vec()
        };
        if !base.is_empty() && !argv.is_empty() {
            let mut combined = base.clone();
            combined.extend(argv.clone());
            if spawn_detached(&combined[0], &combined[1..]) {
                return;
            }
        }
        if !base.is_empty() && !expanded.is_empty() {
            let mut combined = base;
            combined.extend([
                "sh".to_string(),
                "-c".to_string(),
                expanded,
            ]);
            let _ = spawn_detached(&combined[0], &combined[1..]);
        }
        return;
    }
    if !argv.is_empty() && spawn_detached(&argv[0], &argv[1..]) {
        return;
    }
    if !expanded.is_empty() {
        let _ = spawn_detached("sh", &["-c".to_string(), expanded]);
    }
}

fn run_command(command: &str) {
    if command.trim().is_empty() {
        return;
    }
    let _ = spawn_detached(
        "sh",
        &["-c".to_string(), command.to_string()],
    );
}

fn is_boundary_char(ch: Option<char>) -> bool {
    match ch {
        None => true,
        Some(ch) => matches!(
            ch,
            ' ' | '-' | '_' | '.' | '/' | ':' | '&' | '+' | '(' | '[' | '{'
        ),
    }
}

pub(crate) fn match_token(q: &[char], t: &[char]) -> Option<(f64, Vec<usize>)> {
    let m = q.len();
    if m == 0 {
        return None;
    }
    let n = t.len();
    if n < m {
        return None;
    }
    if let Some(at) = t.windows(m).position(|window| window == q) {
        let positions: Vec<usize> = (0..m).map(|offset| at + offset).collect();
        if n == m {
            return Some((100000.0, positions));
        }
        let mut score = 800.0 + m as f64 * 8.0 - at as f64 * 0.5 - (n - m) as f64 * 0.3;
        if at == 0 {
            score += 200.0;
        } else if is_boundary_char(Some(t[at - 1])) {
            score += 160.0;
        }
        return Some((score, positions));
    }
    let mut word_starts = Vec::new();
    for idx in 0..n {
        let prev = if idx == 0 { None } else { Some(t[idx - 1]) };
        if is_boundary_char(prev) && !is_boundary_char(Some(t[idx])) {
            word_starts.push(idx);
        }
    }
    let initials: Vec<char> = word_starts.iter().map(|&idx| t[idx]).collect();
    if initials.len() >= m {
        if let Some(ia) = initials.windows(m).position(|window| window == q) {
            let mut score = 600.0 + m as f64 * 8.0;
            score += if ia == 0 { 120.0 } else { 60.0 };
            let positions: Vec<usize> = word_starts[ia..ia + m].to_vec();
            return Some((score, positions));
        }
    }
    let mut qi = 0;
    let mut prev: isize = -2;
    let mut start: isize = -1;
    let mut score = 0.0;
    let mut positions = Vec::new();
    let mut idx = 0;
    while idx < n && qi < m {
        if t[idx] != q[qi] {
            idx += 1;
            continue;
        }
        if start < 0 {
            start = idx as isize;
        }
        score += 6.0;
        if idx as isize == prev + 1 {
            score += 8.0;
        }
        if idx == 0 || is_boundary_char(Some(t[idx - 1])) {
            score += 18.0;
        }
        positions.push(idx);
        prev = idx as isize;
        qi += 1;
        idx += 1;
    }
    if qi < m {
        return None;
    }
    let span = positions[positions.len() - 1] as isize - start + 1;
    score -= (span - m as isize) as f64 * 2.0;
    score -= (n as isize - span) as f64 * 0.5;
    if score < 60.0 {
        return None;
    }
    Some((score, positions))
}

fn score_entry(entry: &Entry, tokens: &[Vec<char>]) -> Option<(f64, Vec<usize>)> {
    let name: Vec<char> = if !entry.name.is_empty() {
        entry.name.to_lowercase().chars().collect()
    } else {
        entry.id.to_lowercase().chars().collect()
    };
    let generic: Vec<char> = entry.generic_name.to_lowercase().chars().collect();
    let comment: Vec<char> = entry.comment.to_lowercase().chars().collect();
    let ids: Vec<char> = format!("{} {}", entry.id, entry.exec_string)
        .to_lowercase()
        .chars()
        .collect();
    let keywords: Vec<Vec<char>> = entry
        .keywords
        .iter()
        .map(|keyword| keyword.to_lowercase().chars().collect())
        .collect();
    let mut total = 0.0;
    let mut positions: Vec<usize> = Vec::new();
    let mut name_hits = 0;
    for token in tokens {
        let rn = match_token(token, &name);
        let mut best = rn.as_ref().map(|(score, _)| *score).unwrap_or(-1.0);
        for keyword in &keywords {
            if let Some((score, _)) = match_token(token, keyword) {
                if score * 0.7 > best {
                    best = score * 0.7;
                }
            }
        }
        if !generic.is_empty() {
            if let Some((score, _)) = match_token(token, &generic) {
                if score * 0.65 > best {
                    best = score * 0.65;
                }
            }
        }
        if !ids.is_empty() {
            if let Some((score, _)) = match_token(token, &ids) {
                if score * 0.45 > best {
                    best = score * 0.45;
                }
            }
        }
        if !comment.is_empty() {
            if let Some((score, _)) = match_token(token, &comment) {
                if score * 0.3 > best {
                    best = score * 0.3;
                }
            }
        }
        if best < 0.0 {
            return None;
        }
        total += best;
        if let Some((score, rn_positions)) = &rn {
            positions.extend(rn_positions.iter().copied());
            if (best - *score).abs() < f64::EPSILON {
                name_hits += 1;
            }
        }
    }
    if name_hits == tokens.len() && tokens.len() > 1 {
        total += 150.0;
    }
    Some((total, positions))
}

fn recompute_results(state: &mut AppsState) {
    let mut indices: Vec<usize> = state
        .entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| !entry.no_display)
        .map(|(idx, _)| idx)
        .collect();
    indices.sort_by(|&a, &b| {
        state.entries[a]
            .name
            .to_lowercase()
            .cmp(&state.entries[b].name.to_lowercase())
            .then_with(|| state.entries[a].id.cmp(&state.entries[b].id))
    });
    let mut ordered: Vec<usize> = Vec::with_capacity(indices.len());
    let mut seen: HashSet<usize> = HashSet::new();
    for pin in &state.pinned {
        if let Some(&idx) = indices.iter().find(|&&idx| state.entries[idx].id == *pin) {
            if seen.insert(idx) {
                ordered.push(idx);
            }
        }
    }
    for idx in indices {
        if seen.insert(idx) {
            ordered.push(idx);
        }
    }
    let lower = state.query.to_lowercase();
    let tokens: Vec<Vec<char>> = lower
        .split_whitespace()
        .map(|token| token.chars().collect())
        .collect();
    let new_results = if tokens.is_empty() {
        ordered
            .into_iter()
            .map(|idx| ResultRow {
                entry: state.entries[idx].clone(),
                positions: Vec::new(),
            })
            .collect()
    } else {
        let mut scored: Vec<(f64, usize, usize, Vec<usize>)> = Vec::new();
        for (order, idx) in ordered.into_iter().enumerate() {
            if let Some((score, positions)) = score_entry(&state.entries[idx], &tokens) {
                if score >= 0.0 {
                    scored.push((score, order, idx, positions));
                }
            }
        }
        scored.sort_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then_with(|| a.1.cmp(&b.1))
        });
        scored
            .into_iter()
            .take(200)
            .map(|(_, _, idx, positions)| ResultRow {
                entry: state.entries[idx].clone(),
                positions,
            })
            .collect()
    };
    state.results = new_results;
}

fn plain_entries_json(entries: &[Entry]) -> Vec<Value> {
    let mut list: Vec<&Entry> = entries
        .iter()
        .filter(|entry| !entry.no_display)
        .collect();
    list.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    list.into_iter()
        .map(|entry| json!({"id": entry.id.clone(), "name": entry.name.clone()}))
        .collect()
}

fn category_json(entries: &[Entry], cat: &str) -> Vec<Value> {
    category_entries(entries, cat)
        .into_iter()
        .map(|entry| json!({"id": entry.id.clone(), "name": entry.name.clone()}))
        .collect()
}

fn apps_snapshot(state: &AppsState) -> Value {
    let entries = &state.entries;
    let browsers = category_json(entries, "browser");
    let file_managers = category_json(entries, "files");
    let mail_clients = category_json(entries, "mail");
    let terminals = category_json(entries, "terminal");
    let browser_id = full_id(
        entries,
        &effective_default(
            entries,
            &state.mime_defaults,
            &state.system_defaults,
            "x-scheme-handler/http",
        ),
    );
    let files_id = full_id(
        entries,
        &effective_default(
            entries,
            &state.mime_defaults,
            &state.system_defaults,
            "inode/directory",
        ),
    );
    let mail_id = full_id(
        entries,
        &effective_default(
            entries,
            &state.mime_defaults,
            &state.system_defaults,
            "x-scheme-handler/mailto",
        ),
    );
    let terminal_name = if state.term_choice.is_empty() {
        "Automatic".to_string()
    } else {
        display_name(entries, &state.term_choice)
    };
    let browser_name = if browser_id.is_empty() {
        "System default".to_string()
    } else {
        display_name(entries, &browser_id)
    };
    let files_name = if files_id.is_empty() {
        "System default".to_string()
    } else {
        display_name(entries, &files_id)
    };
    let mail_name = if mail_id.is_empty() {
        "Not set".to_string()
    } else {
        display_name(entries, &mail_id)
    };
    let rows = vec![
        json!({"cat": "browser", "label": "Web browser", "icon": "search", "current": browser_name}),
        json!({"cat": "files", "label": "File manager", "icon": "folder", "current": files_name}),
        json!({"cat": "terminal", "label": "Terminal", "icon": "cpu", "current": terminal_name}),
        json!({"cat": "mail", "label": "Email client", "icon": "notifications", "current": mail_name}),
    ];
    json!({
        "type": "apps",
        "entries": plain_entries_json(entries),
        "browsers": browsers,
        "fileManagers": file_managers,
        "mailClients": mail_clients,
        "terminals": terminals,
        "browserId": browser_id,
        "filesId": files_id,
        "mailId": mail_id,
        "termChoice": state.term_choice.clone(),
        "rows": rows,
        "terminalCmd": state.terminal_cmd.clone(),
        "hasTerminalChoice": !state.terminal_cmd.is_empty(),
        "systemDefaults": &state.system_defaults,
        "mimeDefaults": &state.mime_defaults,
    })
}

fn result_json(row: &ResultRow) -> Value {
    let entry = &row.entry;
    json!({
        "id": entry.id.clone(),
        "name": entry.name.clone(),
        "genericName": entry.generic_name.clone(),
        "comment": entry.comment.clone(),
        "keywords": &entry.keywords,
        "icon": entry.icon.clone(),
        "execString": entry.exec_string.clone(),
        "runInTerminal": entry.terminal,
        "positions": &row.positions,
    })
}

fn launcher_snapshot(state: &AppsState) -> Value {
    let results: Vec<Value> = state.results.iter().map(result_json).collect();
    json!({
        "type": "launcher",
        "pinnedIds": &state.pinned,
        "query": state.query.clone(),
        "results": results,
        "terminalCmd": &state.terminal_cmd,
        "hasTerminalChoice": !state.terminal_cmd.is_empty(),
    })
}

fn publish_apps(state: &mut AppsState, ctx: &Ctx) {
    let message = apps_snapshot(state);
    let key = message.to_string();
    if key != state.last_apps_publish {
        state.last_apps_publish = key;
        ctx.publish(message);
    }
}

fn publish_launcher(state: &mut AppsState, ctx: &Ctx) {
    let message = launcher_snapshot(state);
    let key = message.to_string();
    if key != state.last_launcher_publish {
        state.last_launcher_publish = key;
        ctx.publish(message);
    }
}

pub fn run(ctx: Ctx, rx: mpsc::Receiver<Value>, wake_tx: mpsc::Sender<Value>) {
    let (mut desktop_watch, desktop_watch_rx) = crate::file_watch::WatchSink::new();
    register_desktop_watches(&mut desktop_watch);
    let (mut config_watch, config_watch_rx) = crate::file_watch::WatchSink::new();
    register_config_watches(&mut config_watch);
    spawn_watch_forwarder(
        desktop_watch_rx,
        wake_tx.clone(),
        "apps.fs.desktop",
    );
    spawn_watch_forwarder(config_watch_rx, wake_tx.clone(), "apps.fs.config");
    let defaults = thread::spawn(query_system_defaults);
    let (files, sig) = scan_desktop_files();
    let entries = parse_entries(&files);
    let system_defaults = defaults.join().unwrap_or_default();
    let mut state = AppsState {
        entries,
        desktop_sig: sig,
        system_defaults,
        mime_text: String::new(),
        mime_defaults: HashMap::new(),
        mime_stamp: None,
        settings_stamp: None,
        term_choice: String::new(),
        terminal_cmd: Vec::new(),
        query: String::new(),
        results: Vec::new(),
        pinned: load_pinned(),
        last_apps_publish: String::new(),
        last_launcher_publish: String::new(),
    };
    reload_config(&mut state, true);
    recompute_results(&mut state);
    publish_apps(&mut state, &ctx);
    publish_launcher(&mut state, &ctx);

    loop {
        let mut need_scan = false;
        let mut need_config = false;
        match rx.recv_timeout(Duration::from_secs(30)) {
            Ok(message) => {
                let op = message
                    .get("op")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let mut need_apps = false;
                let mut need_launcher = false;
                let mut force_publish = false;
                match op.as_str() {
                    "apps.fs.desktop" => {
                        need_scan = true;
                    }
                    "apps.fs.config" => {
                        need_config = true;
                    }
                    "apps.refresh" | "launcher.refresh" => {
                        let (files, sig) = scan_desktop_files();
                        state.entries = parse_entries(&files);
                        state.desktop_sig = sig;
                        reload_config(&mut state, true);
                        recompute_results(&mut state);
                        register_desktop_watches(&mut desktop_watch);
                        force_publish = true;
                        need_apps = true;
                        need_launcher = true;
                    }
                    "apps.set" => {
                        let cat = message
                            .get("cat")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let id = message
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let full = full_id(&state.entries, &id);
                        if !full.is_empty() {
                            apply_direct_action(&mut state, &cat, &full);
                        }
                        reload_config(&mut state, true);
                        recompute_results(&mut state);
                        force_publish = true;
                        need_apps = true;
                        need_launcher = true;
                    }
                    "apps.reset" => {
                        let cat = message
                            .get("cat")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        reset_direct_action(&mut state, &cat);
                        reload_config(&mut state, true);
                        recompute_results(&mut state);
                        force_publish = true;
                        need_apps = true;
                        need_launcher = true;
                    }
                    "apps.setBrowser" | "apps.setFiles" | "apps.setMail"
                    | "apps.setTerminal" => {
                        let cat = match op.as_str() {
                            "apps.setBrowser" => "browser",
                            "apps.setFiles" => "files",
                            "apps.setMail" => "mail",
                            _ => "terminal",
                        };
                        let id = message
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let full = full_id(&state.entries, &id);
                        if !full.is_empty() {
                            apply_direct_action(&mut state, cat, &full);
                        }
                        reload_config(&mut state, true);
                        recompute_results(&mut state);
                        force_publish = true;
                        need_apps = true;
                        need_launcher = true;
                    }
                    "apps.setMimeDefault" => {
                        let id = message
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let full = full_id(&state.entries, &id);
                        let mimes: Vec<String> = message
                            .get("mimes")
                            .and_then(Value::as_array)
                            .map(|items| {
                                items
                                    .iter()
                                    .filter_map(Value::as_str)
                                    .map(String::from)
                                    .collect()
                            })
                            .unwrap_or_default();
                        if !full.is_empty() && !mimes.is_empty() {
                            let refs: Vec<&str> = mimes.iter().map(String::as_str).collect();
                            set_mime_default_files(&full, &refs);
                            reload_config(&mut state, true);
                            recompute_results(&mut state);
                            force_publish = true;
                            need_apps = true;
                            need_launcher = true;
                        }
                    }
                    "launcher.search" | "launcher.setQuery" => {
                        let query = message
                            .get("query")
                            .or_else(|| message.get("filterQuery"))
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        state.query = query;
                        recompute_results(&mut state);
                        force_publish = true;
                        need_launcher = true;
                    }
                    "launcher.togglePin" => {
                        let id = message
                            .get("id")
                            .or_else(|| message.get("entry"))
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        if !id.is_empty() {
                            if let Some(pos) = state.pinned.iter().position(|pin| *pin == id) {
                                state.pinned.remove(pos);
                            } else {
                                state.pinned.push(id);
                            }
                            save_pinned(&state.pinned);
                            recompute_results(&mut state);
                            need_launcher = true;
                        }
                    }
                    "launcher.setPinned" => {
                        if let Some(items) = message.get("ids").and_then(Value::as_array) {
                            state.pinned = items
                                .iter()
                                .filter_map(Value::as_str)
                                .map(String::from)
                                .collect();
                            save_pinned(&state.pinned);
                            recompute_results(&mut state);
                            need_launcher = true;
                        }
                    }
                    "launcher.launch" => {
                        let id = message
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let entry = state
                            .entries
                            .iter()
                            .find(|entry| {
                                entry.id == id
                                    || entry.id.strip_suffix(".desktop") == Some(id.as_str())
                            })
                            .cloned();
                        if let Some(entry) = entry {
                            launch_entry(&entry, &state.terminal_cmd);
                        }
                    }
                    "launcher.run" => {
                        let command = message
                            .get("command")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        run_command(&command);
                    }
                    _ => {}
                }
                if force_publish {
                    state.last_apps_publish.clear();
                    state.last_launcher_publish.clear();
                }
                if need_apps {
                    publish_apps(&mut state, &ctx);
                }
                if need_launcher {
                    publish_launcher(&mut state, &ctx);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                need_scan = true;
                need_config = true;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        if need_scan {
            let (files, sig) = scan_desktop_files();
            if sig != state.desktop_sig {
                state.desktop_sig = sig;
                state.entries = parse_entries(&files);
                reload_config(&mut state, true);
                recompute_results(&mut state);
                publish_apps(&mut state, &ctx);
                publish_launcher(&mut state, &ctx);
            }
            register_desktop_watches(&mut desktop_watch);
        }
        if need_config {
            if reload_config(&mut state, false) {
                recompute_results(&mut state);
                publish_apps(&mut state, &ctx);
                publish_launcher(&mut state, &ctx);
            }
            register_config_watches(&mut config_watch);
        }
    }
}
