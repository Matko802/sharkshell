use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};
use zbus::object_server::SignalEmitter;
use zbus::{interface, Connection, OwnedVariant};

use crate::Ctx;

const BUS_NAME: &str = "org.freedesktop.Notifications";
const OBJECT_PATH: &str = "/org/freedesktop/Notifications";
const INTERFACE: &str = "org.freedesktop.Notifications";

#[derive(Clone)]
struct Notif {
    id: u32,
    app_name: String,
    desktop_entry: String,
    app_icon: String,
    summary: String,
    body: String,
    urgency: i64,
    expire_timeout: i64,
    image: String,
    time: String,
    actions: Vec<(String, String)>,
}

#[derive(Clone)]
struct Popup {
    notif: Notif,
    leaving: bool,
}

struct NotifState {
    next_id: u32,
    dnd: bool,
    center: Vec<Notif>,
    popups: Vec<Popup>,
    revision: u64,
    last_count: i64,
    published: Option<Value>,
}

static NOTIFS: OnceLock<Mutex<NotifState>> = OnceLock::new();
static CONNECTION: OnceLock<Connection> = OnceLock::new();
static CONTEXT: OnceLock<Ctx> = OnceLock::new();

fn state() -> &'static Mutex<NotifState> {
    NOTIFS.get_or_init(|| {
        Mutex::new(NotifState {
            next_id: 1,
            dnd: false,
            center: Vec::new(),
            popups: Vec::new(),
            revision: 0,
            last_count: 0,
            published: None,
        })
    })
}

fn lock_state() -> MutexGuard<'static, NotifState> {
    state().lock().unwrap_or_else(|error| error.into_inner())
}

fn connection() -> Option<&'static Connection> {
    CONNECTION.get()
}

fn stamp() -> String {
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        libc::localtime_r(&now, &mut tm);
    }
    format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
}

fn hint_string(hints: &HashMap<String, OwnedVariant>, key: &str) -> String {
    hints
        .get(key)
        .and_then(|value| <&str>::try_from(value).ok())
        .unwrap_or("")
        .to_string()
}

fn hint_u8(hints: &HashMap<String, OwnedVariant>, key: &str) -> Option<u8> {
    hints.get(key).and_then(|value| u8::try_from(value).ok())
}

fn parse_actions(raw: &[String]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut index = 0;
    while index + 1 < raw.len() {
        out.push((raw[index].clone(), raw[index + 1].clone()));
        index += 2;
    }
    out
}

fn app_label(notif: &Notif) -> String {
    if !notif.app_name.is_empty() {
        notif.app_name.clone()
    } else if !notif.desktop_entry.is_empty() {
        notif.desktop_entry.clone()
    } else {
        "notification".to_string()
    }
}

fn center_json(notif: &Notif) -> Value {
    json!({
        "notifId": notif.id,
        "app": app_label(notif),
        "desktopEntry": notif.desktop_entry,
        "appName": notif.app_name,
        "appIcon": notif.app_icon,
        "summary": notif.summary,
        "body": notif.body,
        "urgency": notif.urgency,
        "expireTimeout": notif.expire_timeout,
        "image": notif.image,
        "time": notif.time,
    })
}

fn popup_json(popup: &Popup) -> Value {
    let notif = &popup.notif;
    let actions: Vec<Value> = notif
        .actions
        .iter()
        .filter(|(id, _)| id != "default")
        .map(|(id, text)| json!({"id": id, "text": text}))
        .collect();
    json!({
        "notifId": notif.id,
        "app": app_label(notif),
        "desktopEntry": notif.desktop_entry,
        "appName": notif.app_name,
        "appIcon": notif.app_icon,
        "summary": notif.summary,
        "body": notif.body,
        "urgency": notif.urgency,
        "expireTimeout": notif.expire_timeout,
        "image": notif.image,
        "time": notif.time,
        "actions": actions,
        "leaving": popup.leaving,
    })
}

fn publish(ctx: &Ctx, state: &mut NotifState) {
    let count = state.center.len() as i64;
    let message = json!({
        "type": "notifications",
        "dnd": state.dnd,
        "meaningful_count": count,
        "revision": state.revision,
        "notifications": state.center.iter().map(center_json).collect::<Vec<Value>>(),
        "popups": state.popups.iter().map(popup_json).collect::<Vec<Value>>(),
    });
    if state.published.as_ref() != Some(&message) {
        state.published = Some(message.clone());
        ctx.publish(message);
    }
    if state.last_count != count {
        state.last_count = count;
        ctx.publish(json!({"type": "bar_notif", "meaningful_count": count}));
    }
}

fn remove_center(state: &mut NotifState, id: u32) -> bool {
    let before = state.center.len();
    state.center.retain(|notif| notif.id != id);
    if state.center.len() != before {
        state.revision = state.revision.saturating_add(1);
        true
    } else {
        false
    }
}

fn mark_popup_leaving(state: &mut NotifState, id: u32) {
    for popup in state.popups.iter_mut() {
        if popup.notif.id == id && !popup.leaving {
            popup.leaving = true;
        }
    }
}

fn remove_popup_entry(state: &mut NotifState, id: u32) {
    state.popups.retain(|popup| popup.notif.id != id);
}

fn add_popup(state: &mut NotifState, notif: &Notif) {
    state.popups.insert(
        0,
        Popup {
            notif: notif.clone(),
            leaving: false,
        },
    );
    while state.popups.len() > 4 {
        state.popups.pop();
    }
    if state.popups.len() > 3 {
        for index in (0..state.popups.len()).rev() {
            if !state.popups[index].leaving {
                if index == 0 {
                    state.popups.remove(0);
                } else {
                    state.popups[index].leaving = true;
                }
                break;
            }
        }
    }
}

fn default_action(notif: &Notif) -> Option<(&str, &str)> {
    for (id, text) in &notif.actions {
        let lower = text.to_lowercase();
        if id == "default" || lower == "view" || lower == "open" {
            return Some((id.as_str(), text.as_str()));
        }
    }
    None
}

fn emit_notification_closed_sync(id: u32, reason: u32) {
    if let Some(conn) = connection() {
        zbus::block_on(async {
            let _ = conn
                .emit_signal(
                    None::<()>,
                    OBJECT_PATH,
                    INTERFACE,
                    "NotificationClosed",
                    &(id, reason),
                )
                .await;
        });
    }
}

fn emit_action_invoked_sync(id: u32, action: &str) {
    if let Some(conn) = connection() {
        zbus::block_on(async {
            let _ = conn
                .emit_signal(
                    None::<()>,
                    OBJECT_PATH,
                    INTERFACE,
                    "ActionInvoked",
                    &(id, action),
                )
                .await;
        });
    }
}

struct Notifications {
    ctx: Ctx,
}

#[allow(clippy::too_many_arguments)]
fn store_notification(
    ctx: &Ctx,
    replaces_id: u32,
    app_name: String,
    desktop_entry: String,
    app_icon: String,
    summary: String,
    body: String,
    urgency: i64,
    expire_timeout: i64,
    image: String,
    actions: Vec<(String, String)>,
) -> u32 {
    let meaningful = !summary.trim().is_empty()
        || !body.trim().is_empty()
        || !image.trim().is_empty();
    let panels_open = {
        let ui = ctx.ui.lock().unwrap_or_else(|error| error.into_inner());
        ui.notif_panels_open()
    };
    let mut state = lock_state();
    let id = if replaces_id > 0 {
        state.next_id = state.next_id.max(replaces_id.saturating_add(1));
        replaces_id
    } else {
        let value = state.next_id;
        state.next_id = state.next_id.saturating_add(1);
        value
    };
    if !meaningful {
        return id;
    }
    let notif = Notif {
        id,
        app_name,
        desktop_entry,
        app_icon,
        summary,
        body,
        urgency,
        expire_timeout,
        image,
        time: stamp(),
        actions,
    };
    remove_center(&mut state, id);
    remove_popup_entry(&mut state, id);
    state.center.insert(0, notif.clone());
    state.revision = state.revision.saturating_add(1);
    let suppress = panels_open || (state.dnd && urgency != 2);
    if !suppress {
        add_popup(&mut state, &notif);
    }
    publish(ctx, &mut state);
    id
}

pub fn send(
    app_name: &str,
    app_icon: &str,
    summary: &str,
    body: &str,
    urgency: i64,
    expire_timeout: i64,
) -> bool {
    let Some(ctx) = CONTEXT.get() else {
        return false;
    };
    store_notification(
        ctx,
        0,
        app_name.to_string(),
        String::new(),
        app_icon.to_string(),
        summary.to_string(),
        body.to_string(),
        urgency,
        expire_timeout,
        String::new(),
        Vec::new(),
    );
    true
}

#[interface(name = "org.freedesktop.Notifications")]
impl Notifications {
    #[allow(clippy::too_many_arguments)]
    async fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedVariant>,
        expire_timeout: i32,
    ) -> u32 {
        let desktop_entry = hint_string(&hints, "desktop-entry");
        let image = {
            let value = hint_string(&hints, "image-path");
            if value.is_empty() {
                hint_string(&hints, "image_path")
            } else {
                value
            }
        };
        let urgency = hint_u8(&hints, "urgency").unwrap_or(1) as i64;
        let parsed_actions = parse_actions(&actions);
        store_notification(
            &self.ctx,
            replaces_id,
            app_name,
            desktop_entry,
            app_icon,
            summary,
            body,
            urgency,
            expire_timeout as i64,
            image,
            parsed_actions,
        )
    }

    async fn close_notification(
        &self,
        #[zbus(connection)] conn: &Connection,
        id: u32,
    ) {
        let existed = {
            let mut state = lock_state();
            let existed = remove_center(&mut state, id);
            if existed {
                mark_popup_leaving(&mut state, id);
                publish(&self.ctx, &mut state);
            }
            existed
        };
        if existed {
            let _ = conn
                .emit_signal(
                    None::<()>,
                    OBJECT_PATH,
                    INTERFACE,
                    "NotificationClosed",
                    &(id, 3u32),
                )
                .await;
        }
    }

    async fn get_capabilities(&self) -> Vec<String> {
        vec![
            "actions".to_string(),
            "body".to_string(),
            "body-markup".to_string(),
            "icon-static".to_string(),
            "image".to_string(),
            "persistence".to_string(),
        ]
    }

    async fn get_server_information(&self) -> (String, String, String, String) {
        (
            "sharkshell".to_string(),
            "sharkshell".to_string(),
            "1.0".to_string(),
            "1.2".to_string(),
        )
    }

    #[zbus(signal)]
    async fn notification_closed(
        signal_emitter: &SignalEmitter<'_>,
        id: u32,
        reason: u32,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn action_invoked(
        signal_emitter: &SignalEmitter<'_>,
        id: u32,
        action_key: &str,
    ) -> zbus::Result<()>;
}

pub fn handle(ctx: &Ctx, message: &Value) -> bool {
    let op = message.get("op").and_then(Value::as_str).unwrap_or("");
    if !matches!(
        op,
        "notif.dnd"
            | "notif.toggleDnd"
            | "notif.clear"
            | "notif.dismiss"
            | "notif.hidePopups"
            | "notif.removePopup"
            | "notif.invokeAction"
            | "notif.activate"
            | "notif.focusPopup"
            | "notif.refresh"
    ) {
        return false;
    }
    let mut state = lock_state();
    match op {
        "notif.dnd" => {
            let enabled = message
                .get("value")
                .or_else(|| message.get("enabled"))
                .and_then(Value::as_bool)
                .unwrap_or(!state.dnd);
            state.dnd = enabled;
            if enabled {
                state.popups.clear();
            }
        }
        "notif.toggleDnd" => {
            state.dnd = !state.dnd;
            if state.dnd {
                state.popups.clear();
            }
        }
        "notif.clear" => {
            let ids: Vec<u32> = state.center.iter().map(|notif| notif.id).collect();
            state.center.clear();
            state.popups.clear();
            if !ids.is_empty() {
                state.revision = state.revision.saturating_add(1);
            }
            publish(ctx, &mut state);
            for id in ids {
                emit_notification_closed_sync(id, 2);
            }
            return true;
        }
        "notif.dismiss" => {
            let id = message.get("id").and_then(Value::as_u64).unwrap_or(0) as u32;
            let existed = remove_center(&mut state, id);
            mark_popup_leaving(&mut state, id);
            publish(ctx, &mut state);
            if existed {
                emit_notification_closed_sync(id, 2);
            }
            return true;
        }
        "notif.hidePopups" => {
            state.popups.clear();
        }
        "notif.removePopup" => {
            let id = message.get("id").and_then(Value::as_u64).unwrap_or(0) as u32;
            remove_popup_entry(&mut state, id);
        }
        "notif.invokeAction" => {
            let id = message.get("id").and_then(Value::as_u64).unwrap_or(0) as u32;
            let act_id = message
                .get("action")
                .or_else(|| message.get("actId"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let found = state
                .center
                .iter()
                .find(|notif| notif.id == id)
                .and_then(|notif| {
                    notif
                        .actions
                        .iter()
                        .find(|(action, _)| action == &act_id)
                        .map(|_| true)
                })
                .unwrap_or(false);
            if found {
                emit_action_invoked_sync(id, &act_id);
                let existed = remove_center(&mut state, id);
                mark_popup_leaving(&mut state, id);
                publish(ctx, &mut state);
                if existed {
                    emit_notification_closed_sync(id, 2);
                }
                return true;
            }
        }
        "notif.activate" | "notif.focusPopup" => {
            let id = message.get("id").and_then(Value::as_u64).unwrap_or(0) as u32;
            let target = state
                .center
                .iter()
                .find(|notif| notif.id == id)
                .cloned();
            if let Some(notif) = target {
                if let Some((action, _)) = default_action(&notif) {
                    let action = action.to_string();
                    emit_action_invoked_sync(id, &action);
                }
                let app = if !notif.desktop_entry.is_empty() {
                    notif.desktop_entry.clone()
                } else {
                    notif.app_name.clone()
                };
                if !app.is_empty() {
                    thread::spawn(move || crate::focus::focus_pid(-1, &app));
                }
            }
            return true;
        }
        _ => {}
    }
    publish(ctx, &mut state);
    true
}

pub fn run(ctx: Ctx) {
    let _ = CONTEXT.set(ctx.clone());
    let interface = Notifications { ctx: ctx.clone() };
    let built = zbus::block_on(async {
        zbus::connection::Builder::session()
            .name(BUS_NAME)
            .serve_at(OBJECT_PATH, interface)
            .build()
            .await
    });
    let conn = match built {
        Ok(conn) => conn,
        Err(error) => {
            eprintln!("sharkshelld: notification server failed: {}", error);
            return;
        }
    };
    let _ = CONNECTION.set(conn);
    {
        let mut state = lock_state();
        publish(&ctx, &mut state);
    }
    loop {
        thread::sleep(Duration::from_secs(3600));
    }
}
