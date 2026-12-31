use std::sync::{Mutex, MutexGuard, OnceLock};

use zbus::Connection;

static SYSTEM: OnceLock<Mutex<Option<Connection>>> = OnceLock::new();
static SESSION: OnceLock<Mutex<Option<Connection>>> = OnceLock::new();

fn lock(cell: &'static OnceLock<Mutex<Option<Connection>>>) -> MutexGuard<'static, Option<Connection>> {
    cell.get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

fn cached(
    cell: &'static OnceLock<Mutex<Option<Connection>>>,
    system: bool,
) -> Option<Connection> {
    let mut guard = lock(cell);
    if let Some(connection) = guard.as_ref() {
        return Some(connection.clone());
    }
    let connection = zbus::block_on(async move {
        if system {
            Connection::system().await.ok()
        } else {
            Connection::session().await.ok()
        }
    })?;
    *guard = Some(connection.clone());
    Some(connection)
}

pub fn system() -> Option<Connection> {
    cached(&SYSTEM, true)
}

pub fn session() -> Option<Connection> {
    cached(&SESSION, false)
}

pub fn clear_system() {
    *lock(&SYSTEM) = None;
}

pub fn clear_session() {
    *lock(&SESSION) = None;
}
