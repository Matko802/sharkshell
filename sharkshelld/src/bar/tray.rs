use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use zbus::message::Header;
use zbus::OwnedObjectPath;

use crate::icons::TrayIconSource;

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";

#[derive(Clone, Debug)]
pub struct TrayItem {
    pub key: String,
    pub bus: String,
    pub path: String,
    pub title: String,
    pub icon: TrayIconSource,
    pub passive: bool,
    pub item_is_menu: bool,
    pub has_menu: bool,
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
                let watcher = Watcher {
                    list: registrations,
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
            });
        });
    }
    thread::spawn(move || {
        zbus::block_on(async move {
            let conn = match zbus::connection::Builder::session()
                .method_timeout(Duration::from_millis(500))
                .build()
                .await
            {
                Ok(conn) => conn,
                Err(err) => {
                    eprintln!("sharkshell-bar: tray bus unavailable: {}", err);
                    return;
                }
            };
            let mut last_sig = String::from("<none>");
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
                async_io::Timer::after(Duration::from_millis(700)).await;
            }
        });
    });
}

async fn fetch_registered(conn: &zbus::Connection) -> Vec<String> {
    let proxy = match zbus::Proxy::new(conn, WATCHER, WATCHER_PATH, WATCHER).await {
        Ok(proxy) => proxy,
        Err(_) => return Vec::new(),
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
    let proxy = zbus::Proxy::new(conn, bus, path, "org.kde.StatusNotifierItem")
        .await
        .ok()?;
    let id = proxy
        .get_property::<String>("Id")
        .await
        .unwrap_or_default();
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
    let has_menu = proxy
        .get_property::<OwnedObjectPath>("Menu")
        .await
        .map(|p| p.as_str() != "/")
        .unwrap_or(false);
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
        out.push_str(&item.title);
        out.push('|');
        out.push_str(&item.icon.name);
        out.push('|');
        out.push_str(&item.icon.theme_path);
        out.push('|');
        out.push(if item.passive { '1' } else { '0' });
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
                if let Ok(proxy) = zbus::Proxy::new(&conn, bus.as_str(), path.as_str(), "org.kde.StatusNotifierItem").await {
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
                if let Ok(proxy) = zbus::Proxy::new(&conn, bus.as_str(), path.as_str(), "org.kde.StatusNotifierItem").await {
                    let _ = proxy.call_method("SecondaryActivate", &(x, y)).await;
                }
            }
        });
    });
}

pub fn context_menu(bus: String, path: String, x: i32, y: i32) {
    thread::spawn(move || {
        zbus::block_on(async move {
            if let Ok(conn) = zbus::Connection::session().await {
                if let Ok(proxy) = zbus::Proxy::new(&conn, bus.as_str(), path.as_str(), "org.kde.StatusNotifierItem").await {
                    let _ = proxy.call_method("ContextMenu", &(x, y)).await;
                }
            }
        });
    });
}

pub fn scroll(bus: String, path: String, delta: i32) {
    thread::spawn(move || {
        zbus::block_on(async move {
            if let Ok(conn) = zbus::Connection::session().await {
                if let Ok(proxy) = zbus::Proxy::new(&conn, bus.as_str(), path.as_str(), "org.kde.StatusNotifierItem").await {
                    let _ = proxy.call_method("Scroll", &(delta, "vertical")).await;
                }
            }
        });
    });
}
