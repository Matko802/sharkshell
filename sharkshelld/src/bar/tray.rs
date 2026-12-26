use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use zbus::message::Header;
use zbus::proxy::{Builder, CacheProperties};
use zbus::OwnedObjectPath;

use crate::bar::icons::TrayIconSource;

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";

async fn open_proxy<'a>(
    conn: &'a zbus::Connection,
    bus: &'a str,
    path: &'a str,
    interface: &'a str,
) -> Result<zbus::Proxy<'a>, zbus::Error> {
    Builder::<zbus::Proxy<'a>>::new(conn)
        .destination(bus)
        .path(path)
        .interface(interface)
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

#[derive(Clone, Debug)]
pub struct TrayItem {
    pub key: String,
    pub bus: String,
    pub path: String,
    pub menu_path: String,
    pub title: String,
    pub icon: TrayIconSource,
    pub passive: bool,
    pub item_is_menu: bool,
    pub has_menu: bool,
}

#[derive(Clone, Debug)]
pub struct MenuEntry {
    pub id: i32,
    pub text: String,
    pub enabled: bool,
    pub visible: bool,
    pub separator: bool,
    pub has_children: bool,
    pub checkable: bool,
    pub checked: bool,
    pub icon_name: String,
    pub children: Vec<MenuEntry>,
}

struct Watcher {
    list: Arc<Mutex<Vec<String>>>,
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&self, service: String, #[zbus(header)] hdr: Header<'_>) {
        let sender = hdr.sender().map(|s| s.to_string()).unwrap_or_default();
        let entry = if service.starts_with('/') {
            format!("{}{}", sender, service)
        } else if service.is_empty() {
            format!("{}/StatusNotifierItem", sender)
        } else {
            format!("{}/StatusNotifierItem", service)
        };
        if let Ok(mut list) = self.list.lock() {
            if !list.contains(&entry) {
                list.push(entry);
            }
        }
    }

    fn register_status_notifier_host(&self, _service: String) {}

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.list.lock().map(|l| l.clone()).unwrap_or_default()
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
}

pub fn start(tx: calloop::channel::Sender<Vec<TrayItem>>) {
    let registrations: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let owned = Arc::new(Mutex::new(false));
    {
        let registrations = registrations.clone();
        let owned = owned.clone();
        thread::spawn(move || {
            zbus::block_on(async move {
                loop {
                    let watcher = Watcher {
                        list: registrations.clone(),
                    };
                    let built = zbus::connection::Builder::session()
                        .method_timeout(Duration::from_millis(500))
                        .name(WATCHER)
                        .serve_at(WATCHER_PATH, watcher)
                        .build()
                        .await;
                    if built.is_ok() {
                        if let Ok(mut flag) = owned.lock() {
                            *flag = true;
                        }
                        loop {
                            async_io::Timer::after(Duration::from_secs(3600)).await;
                        }
                    }
                    async_io::Timer::after(Duration::from_millis(500)).await;
                }
            });
        });
    }
    let discover_registrations = registrations.clone();
    let discover_owned = owned.clone();
    thread::spawn(move || {
        zbus::block_on(async move {
            let conn = match zbus::connection::Builder::session()
                .method_timeout(Duration::from_millis(500))
                .build()
                .await
            {
                Ok(conn) => conn,
                Err(_) => return,
            };
            let dbus = zbus::fdo::DBusProxy::new(&conn).await.ok();
            loop {
                let is_owner = discover_owned.lock().map(|v| *v).unwrap_or(false);
                if is_owner {
                    discover_items(&conn, &dbus, &discover_registrations).await;
                    async_io::Timer::after(Duration::from_secs(5)).await;
                } else {
                    async_io::Timer::after(Duration::from_millis(500)).await;
                }
            }
        });
    });
    thread::spawn(move || {
        zbus::block_on(async move {
            let conn = match zbus::connection::Builder::session()
                .method_timeout(Duration::from_millis(500))
                .build()
                .await
            {
                Ok(conn) => conn,
                Err(err) => {
                    eprintln!("sharkshelld: bar tray bus unavailable: {}", err);
                    return;
                }
            };
            let mut last_sig = String::from("<none>");
            let dbus = zbus::fdo::DBusProxy::new(&conn).await.ok();
            loop {
                let is_owner = owned.lock().map(|v| *v).unwrap_or(false);
                let entries = if is_owner {
                    registrations
                        .lock()
                        .map(|l| l.clone())
                        .unwrap_or_default()
                } else {
                    fetch_registered(&conn).await
                };
                let mut items = Vec::new();
                for entry in entries {
                    let (bus, path) = split_entry(&entry);
                    if bus.is_empty() || path.is_empty() {
                        continue;
                    }
                    let alive = match &dbus {
                        Some(proxy) => match zbus::names::BusName::try_from(bus.as_str()) {
                            Ok(name) => proxy.name_has_owner(name).await.unwrap_or(true),
                            Err(_) => false,
                        },
                        None => true,
                    };
                    if !alive {
                        if is_owner {
                            if let Ok(mut list) = registrations.lock() {
                                list.retain(|registered| registered != &entry);
                            }
                        }
                        continue;
                    }
                    if let Some(item) = read_item(&conn, &bus, &path).await {
                        items.push(item);
                    }
                }
                let sig = signature(&items);
                if sig != last_sig {
                    last_sig = sig;
                    if tx.send(items).is_err() {
                        return;
                    }
                }
                async_io::Timer::after(Duration::from_millis(200)).await;
            }
        });
    });
}

async fn discover_items(
    conn: &zbus::Connection,
    dbus: &Option<zbus::fdo::DBusProxy<'_>>,
    registrations: &Arc<Mutex<Vec<String>>>,
) {
    let Some(dbus) = dbus else {
        return;
    };
    let Ok(names) = dbus.list_names().await else {
        return;
    };
    let entries = registrations
        .lock()
        .map(|l| l.clone())
        .unwrap_or_default();
    let own = conn.unique_name().map(|name| name.to_string());
    let mut known = HashSet::new();
    for entry in entries.iter() {
        let (bus, _) = split_entry(entry);
        if bus.is_empty() {
            continue;
        }
        known.insert(bus.clone());
        if !bus.starts_with(':') {
            if let Ok(name) = zbus::names::BusName::try_from(bus.as_str()) {
                if let Ok(owner) = dbus.get_name_owner(name).await {
                    known.insert(owner.to_string());
                }
            }
        }
    }
    let mut found = Vec::new();
    for name in names {
        let name = name.to_string();
        if name == WATCHER || Some(&name) == own.as_ref() || known.contains(&name) {
            continue;
        }
        if name.starts_with("org.freedesktop.") {
            continue;
        }
        if !name.starts_with(':') {
            if let Ok(bus) = zbus::names::BusName::try_from(name.as_str()) {
                if let Ok(owner) = dbus.get_name_owner(bus).await {
                    if known.contains(&owner.to_string()) {
                        continue;
                    }
                }
            }
        }
        let Ok(proxy) = open_proxy(conn, name.as_str(), "/StatusNotifierItem", "org.kde.StatusNotifierItem").await else {
            continue;
        };
        if proxy.get_property::<String>("Id").await.is_err() {
            continue;
        }
        let entry = format!("{}/StatusNotifierItem", name);
        known.insert(name);
        found.push(entry);
    }
    if found.is_empty() {
        return;
    }
    if let Ok(mut list) = registrations.lock() {
        for entry in found {
            if !list.contains(&entry) {
                list.push(entry);
            }
        }
    }
}

async fn fetch_registered(conn: &zbus::Connection) -> Vec<String> {
    let Ok(proxy) = open_proxy(conn, WATCHER, WATCHER_PATH, WATCHER).await else {
        return Vec::new();
    };
    proxy
        .get_property::<Vec<String>>("RegisteredStatusNotifierItems")
        .await
        .unwrap_or_default()
}

fn split_entry(entry: &str) -> (String, String) {
    if let Some(idx) = entry.find('/') {
        (
            entry[..idx].to_string(),
            entry[idx..].to_string(),
        )
    } else {
        (entry.to_string(), "/StatusNotifierItem".to_string())
    }
}

async fn read_item(conn: &zbus::Connection, bus: &str, path: &str) -> Option<TrayItem> {
    let proxy = open_proxy(conn, bus, path, "org.kde.StatusNotifierItem").await.ok()?;
    let id = proxy.get_property::<String>("Id").await.ok()?;
    let title = proxy
        .get_property::<String>("Title")
        .await
        .unwrap_or_default();
    let status = proxy
        .get_property::<String>("Status")
        .await
        .unwrap_or_else(|_| "Active".to_string());
    let icon_name = proxy
        .get_property::<String>("IconName")
        .await
        .unwrap_or_default();
    let theme_path = proxy
        .get_property::<String>("IconThemePath")
        .await
        .unwrap_or_default();
    let pixmaps = proxy
        .get_property::<Vec<(i32, i32, Vec<u8>)>>("IconPixmap")
        .await
        .unwrap_or_default();
    let item_is_menu = proxy
        .get_property::<bool>("ItemIsMenu")
        .await
        .unwrap_or(false);
    let menu_path = proxy
        .get_property::<OwnedObjectPath>("Menu")
        .await
        .map(|p| p.as_str().to_string())
        .unwrap_or_default();
    let has_menu = !menu_path.is_empty() && menu_path != "/";
    let menu_path = if has_menu { menu_path } else { String::new() };
    let key = format!("{}{}", bus, path);
    let display_id = if !id.trim().is_empty() {
        id
    } else if !title.trim().is_empty() {
        title.clone()
    } else {
        key.clone()
    };
    Some(TrayItem {
        key,
        bus: bus.to_string(),
        path: path.to_string(),
        menu_path,
        title: if title.is_empty() { display_id } else { title },
        icon: TrayIconSource {
            name: icon_name,
            theme_path,
            pixmaps,
        },
        passive: status == "Passive",
        item_is_menu,
        has_menu,
    })
}

fn signature(items: &[TrayItem]) -> String {
    let mut out = String::new();
    for item in items {
        out.push_str(&item.key);
        out.push('|');
        out.push_str(&item.menu_path);
        out.push('|');
        out.push_str(&item.title);
        out.push('|');
        out.push_str(&item.icon.name);
        out.push('|');
        out.push_str(&item.icon.theme_path);
        out.push('|');
        out.push(if item.passive { '1' } else { '0' });
        out.push('|');
        out.push(if item.item_is_menu { '1' } else { '0' });
        out.push(if item.has_menu { '1' } else { '0' });
        out.push('|');
        for (w, h, data) in &item.icon.pixmaps {
            out.push_str(&format!("{}x{}:{}:", w, h, data.len()));
            if let Some(first) = data.first() {
                out.push_str(&first.to_string());
            }
            if let Some(last) = data.last() {
                out.push_str(&last.to_string());
            }
        }
        out.push(';');
    }
    out
}

pub fn activate(bus: String, path: String, x: i32, y: i32) {
    thread::spawn(move || {
        zbus::block_on(async move {
            if let Ok(conn) = zbus::Connection::session().await {
                if let Ok(proxy) = open_proxy(&conn, bus.as_str(), path.as_str(), "org.kde.StatusNotifierItem").await {
                    let _ = proxy.call_method("Activate", &(x, y)).await;
                }
            }
        });
    });
}

pub fn secondary_activate(bus: String, path: String, x: i32, y: i32) {
    thread::spawn(move || {
        zbus::block_on(async move {
            if let Ok(conn) = zbus::Connection::session().await {
                if let Ok(proxy) = open_proxy(&conn, bus.as_str(), path.as_str(), "org.kde.StatusNotifierItem").await {
                    let _ = proxy.call_method("SecondaryActivate", &(x, y)).await;
                }
            }
        });
    });
}

pub fn scroll(bus: String, path: String, delta: i32) {
    thread::spawn(move || {
        zbus::block_on(async move {
            if let Ok(conn) = zbus::Connection::session().await {
                if let Ok(proxy) = open_proxy(&conn, bus.as_str(), path.as_str(), "org.kde.StatusNotifierItem").await {
                    let _ = proxy.call_method("Scroll", &(delta, "vertical")).await;
                }
            }
        });
    });
}

fn unwrap_variant<'a, 'b>(value: &'b zbus::Variant<'a>) -> &'b zbus::Variant<'a> {
    match value {
        zbus::Variant::Variant(inner) => unwrap_variant(inner),
        _ => value,
    }
}

fn variant_i32(value: &zbus::Variant<'_>) -> Option<i32> {
    match unwrap_variant(value) {
        zbus::Variant::I32(v) => Some(*v),
        zbus::Variant::U32(v) => Some(*v as i32),
        zbus::Variant::I64(v) => Some(*v as i32),
        zbus::Variant::U64(v) => Some(*v as i32),
        zbus::Variant::I16(v) => Some(*v as i32),
        zbus::Variant::U16(v) => Some(*v as i32),
        zbus::Variant::U8(v) => Some(*v as i32),
        _ => None,
    }
}

fn variant_bool(value: &zbus::Variant<'_>) -> Option<bool> {
    match unwrap_variant(value) {
        zbus::Variant::Bool(v) => Some(*v),
        _ => None,
    }
}

fn variant_string(value: &zbus::Variant<'_>) -> Option<String> {
    match unwrap_variant(value) {
        zbus::Variant::Str(v) => Some(v.to_string()),
        _ => None,
    }
}

fn parse_node(structure: &zbus::Structure<'_>) -> Option<MenuEntry> {
    let fields = structure.fields();
    if fields.len() < 3 {
        return None;
    }
    let id = variant_i32(&fields[0])?;
    let props = match unwrap_variant(&fields[1]) {
        zbus::Variant::Dict(dict) => dict,
        _ => return None,
    };
    let child_list = match unwrap_variant(&fields[2]) {
        zbus::Variant::Array(array) => array,
        _ => return None,
    };
    let mut text = String::new();
    let mut enabled = true;
    let mut visible = true;
    let mut separator = false;
    let mut toggle_type = String::new();
    let mut toggle_state = 0i32;
    let mut children_display = String::new();
    let mut icon_name = String::new();
    for (key, value) in props.iter() {
        let Some(key) = variant_string(key) else {
            continue;
        };
        match key.as_str() {
            "label" => {
                if let Some(value) = variant_string(value) {
                    text = value;
                }
            }
            "enabled" => {
                if let Some(value) = variant_bool(value) {
                    enabled = value;
                }
            }
            "visible" => {
                if let Some(value) = variant_bool(value) {
                    visible = value;
                }
            }
            "type" => {
                if let Some(value) = variant_string(value) {
                    separator = value == "separator";
                }
            }
            "toggle-type" => {
                if let Some(value) = variant_string(value) {
                    toggle_type = value;
                }
            }
            "toggle-state" => {
                if let Some(value) = variant_i32(value) {
                    toggle_state = value;
                }
            }
            "children-display" => {
                if let Some(value) = variant_string(value) {
                    children_display = value;
                }
            }
            "icon-name" | "icon" => {
                if let Some(value) = variant_string(value) {
                    if icon_name.is_empty() {
                        icon_name = value;
                    }
                }
            }
            _ => {}
        }
    }
    let mut children = Vec::new();
    for child in child_list.iter() {
        let zbus::Variant::Structure(structure) = unwrap_variant(child) else {
            continue;
        };
        if let Some(entry) = parse_node(structure) {
            children.push(entry);
        }
    }
    let has_children = children_display == "submenu" || !children.is_empty();
    let checkable = toggle_type == "checkmark" || toggle_type == "radio";
    Some(MenuEntry {
        id,
        text,
        enabled,
        visible,
        separator,
        has_children,
        checkable,
        checked: toggle_state == 1,
        icon_name,
        children,
    })
}

pub fn fetch_menu(bus: String, menu_path: String) -> Option<Vec<MenuEntry>> {
    zbus::block_on(async move {
        let conn = zbus::connection::Builder::session()
            .method_timeout(Duration::from_millis(1500))
            .build()
            .await
            .ok()?;
        let proxy = open_proxy(&conn, bus.as_str(), menu_path.as_str(), "com.canonical.dbusmenu")
            .await
            .ok()?;
        let _ = proxy.call_method("AboutToShow", &0i32).await;
        let reply = proxy
            .call_method("GetLayout", &(0i32, -1i32, Vec::<String>::new()))
            .await
            .ok()?;
        let body = reply.body();
        let tuple = body
            .deserialize::<zbus::DynamicTuple<(u32, zbus::OwnedStructure)>>()
            .ok()?;
        let (_, layout) = tuple.0;
        let root = parse_node(&layout.0)?;
        Some(root.children)
    })
}

pub fn send_menu_event(bus: String, menu_path: String, id: i32) {
    thread::spawn(move || {
        zbus::block_on(async move {
            if let Ok(conn) = zbus::Connection::session().await {
                if let Ok(proxy) = open_proxy(&conn, bus.as_str(), menu_path.as_str(), "com.canonical.dbusmenu").await {
                    let data = zbus::Variant::new(0i32);
                    let _ = proxy.call_method("Event", &(id, "clicked", data, 0u32)).await;
                }
            }
        });
    });
}
