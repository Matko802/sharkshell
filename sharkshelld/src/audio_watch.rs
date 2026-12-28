use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use serde_json::Value;

const PW_VERSION_REGISTRY: u32 = 3;
const PW_VERSION_NODE: u32 = 3;
const PW_VERSION_METADATA: u32 = 3;
const SPA_PARAM_PROPS: u32 = 2;

const METADATA_TYPE: &CStr = c"PipeWire:Interface:Metadata";
const NODE_TYPE: &CStr = c"PipeWire:Interface:Node";

#[repr(C)]
struct SpaList {
    next: *mut SpaList,
    prev: *mut SpaList,
}

#[repr(C)]
struct SpaCallbacks {
    funcs: *const c_void,
    data: *mut c_void,
}

#[repr(C)]
struct SpaHook {
    link: SpaList,
    cb: SpaCallbacks,
    removed: Option<unsafe extern "C" fn(*mut SpaHook)>,
    priv_data: *mut c_void,
}

#[repr(C)]
struct SpaDictItem {
    key: *const c_char,
    value: *const c_char,
}

#[repr(C)]
struct SpaDict {
    flags: u32,
    n_items: u32,
    items: *const SpaDictItem,
}

#[repr(C)]
struct PwCoreEvents {
    version: u32,
    info: Option<unsafe extern "C" fn(*mut c_void, *const c_void)>,
    done: Option<unsafe extern "C" fn(*mut c_void, u32, c_int)>,
    ping: Option<unsafe extern "C" fn(*mut c_void, u32, c_int)>,
    error: Option<unsafe extern "C" fn(*mut c_void, u32, c_int, c_int, *const c_char)>,
    remove_id: Option<unsafe extern "C" fn(*mut c_void, u32)>,
    bound_id: Option<unsafe extern "C" fn(*mut c_void, u32, u32)>,
    add_mem: Option<unsafe extern "C" fn(*mut c_void, u32, u32, c_int, u32)>,
    remove_mem: Option<unsafe extern "C" fn(*mut c_void, u32)>,
    bound_props: Option<unsafe extern "C" fn(*mut c_void, u32, u32, *const SpaDict)>,
}

#[repr(C)]
struct PwRegistryEvents {
    version: u32,
    global: Option<
        unsafe extern "C" fn(*mut c_void, u32, u32, *const c_char, u32, *const SpaDict),
    >,
    global_remove: Option<unsafe extern "C" fn(*mut c_void, u32)>,
}

#[repr(C)]
struct PwNodeEvents {
    version: u32,
    info: Option<unsafe extern "C" fn(*mut c_void, *const c_void)>,
    param: Option<
        unsafe extern "C" fn(*mut c_void, c_int, u32, u32, u32, *const c_void),
    >,
}

#[repr(C)]
struct PwMetadataEvents {
    version: u32,
    property: Option<
        unsafe extern "C" fn(*mut c_void, u32, *const c_char, *const c_char, *const c_char) -> c_int,
    >,
}

unsafe extern "C" {
    fn pw_init(argc: *mut c_int, argv: *mut *mut *mut c_char);
    fn pw_main_loop_new(properties: *const c_void) -> *mut c_void;
    fn pw_main_loop_get_loop(loop_: *mut c_void) -> *mut c_void;
    fn pw_main_loop_run(loop_: *mut c_void) -> c_int;
    fn pw_main_loop_quit(loop_: *mut c_void) -> c_int;
    fn pw_main_loop_destroy(loop_: *mut c_void);
    fn pw_context_new(
        loop_: *mut c_void,
        properties: *mut c_void,
        user_data_size: usize,
    ) -> *mut c_void;
    fn pw_context_connect(
        context: *mut c_void,
        properties: *mut c_void,
        user_data_size: usize,
    ) -> *mut c_void;
    fn pw_context_destroy(context: *mut c_void);
    fn pw_core_add_listener(
        core: *mut c_void,
        listener: *mut SpaHook,
        events: *const PwCoreEvents,
        data: *mut c_void,
    ) -> c_int;
    fn pw_core_get_registry(
        core: *mut c_void,
        version: u32,
        user_data_size: usize,
    ) -> *mut c_void;
    fn pw_core_disconnect(core: *mut c_void) -> c_int;
    fn pw_registry_add_listener(
        registry: *mut c_void,
        listener: *mut SpaHook,
        events: *const PwRegistryEvents,
        data: *mut c_void,
    ) -> c_int;
    fn pw_registry_bind(
        registry: *mut c_void,
        id: u32,
        type_: *const c_char,
        version: u32,
        user_data_size: usize,
    ) -> *mut c_void;
    fn pw_node_add_listener(
        node: *mut c_void,
        listener: *mut SpaHook,
        events: *const PwNodeEvents,
        data: *mut c_void,
    ) -> c_int;
    fn pw_node_subscribe_params(node: *mut c_void, ids: *mut u32, n_ids: u32) -> c_int;
    fn pw_proxy_add_object_listener(
        proxy: *mut c_void,
        listener: *mut SpaHook,
        funcs: *const c_void,
        data: *mut c_void,
    );
    fn pw_proxy_destroy(proxy: *mut c_void);
}

struct NodeEntry {
    id: u32,
    name: String,
}

struct Watcher {
    cb: extern "C" fn(*mut c_void),
    cb_data: *mut c_void,
    loop_: *mut c_void,
    registry: *mut c_void,
    registry_listener: SpaHook,
    core_listener: SpaHook,
    metadata: *mut c_void,
    metadata_listener: SpaHook,
    metadata_id: u32,
    node: *mut c_void,
    node_listener: SpaHook,
    node_id: u32,
    param_seen: bool,
    nodes: Vec<NodeEntry>,
    sink_name: Option<String>,
    have_sink: bool,
}

fn zeroed_hook() -> SpaHook {
    unsafe { std::mem::zeroed() }
}

unsafe fn remove_hook(hook: &mut SpaHook) {
    unsafe {
        if !hook.link.prev.is_null() {
            let prev = hook.link.prev;
            let next = hook.link.next;
            (*prev).next = next;
            (*next).prev = prev;
        }
        if let Some(removed) = hook.removed {
            removed(hook);
        }
    }
}

unsafe fn dict_lookup(dict: *const SpaDict, key: &[u8]) -> Option<Vec<u8>> {
    unsafe {
        if dict.is_null() {
            return None;
        }
        let dict = &*dict;
        if dict.n_items == 0 || dict.items.is_null() {
            return None;
        }
        for index in 0..dict.n_items as usize {
            let item = &*dict.items.add(index);
            if item.key.is_null() || item.value.is_null() {
                continue;
            }
            if CStr::from_ptr(item.key).to_bytes() == key {
                return Some(CStr::from_ptr(item.value).to_bytes().to_vec());
            }
        }
        None
    }
}

fn notify(watcher: &Watcher) {
    (watcher.cb)(watcher.cb_data);
}

unsafe fn unbind_node(watcher: &mut Watcher) {
    unsafe {
        if !watcher.node.is_null() {
            remove_hook(&mut watcher.node_listener);
            pw_proxy_destroy(watcher.node);
            watcher.node = null_mut();
        }
        watcher.node_id = 0;
        watcher.param_seen = false;
    }
}

unsafe fn bind_node(watcher: &mut Watcher, id: u32) {
    unsafe {
        if !watcher.node.is_null() && watcher.node_id == id {
            return;
        }
        unbind_node(watcher);
        let node = pw_registry_bind(
            watcher.registry,
            id,
            NODE_TYPE.as_ptr(),
            PW_VERSION_NODE,
            0,
        );
        if node.is_null() {
            return;
        }
        watcher.node = node;
        watcher.node_id = id;
        watcher.node_listener = zeroed_hook();
        pw_node_add_listener(
            node,
            &mut watcher.node_listener,
            &NODE_EVENTS,
            watcher as *mut Watcher as *mut c_void,
        );
        let mut param = SPA_PARAM_PROPS;
        pw_node_subscribe_params(node, &mut param, 1);
    }
}

unsafe fn bind_sink_node(watcher: &mut Watcher) {
    unsafe {
        let Some(sink_name) = watcher.sink_name.clone() else {
            unbind_node(watcher);
            return;
        };
        let node_id = watcher
            .nodes
            .iter()
            .find(|entry| entry.name == sink_name)
            .map(|entry| entry.id);
        match node_id {
            Some(id) => bind_node(watcher, id),
            None => unbind_node(watcher),
        }
    }
}

unsafe extern "C" fn on_core_error(
    data: *mut c_void,
    _id: u32,
    _seq: c_int,
    _res: c_int,
    _message: *const c_char,
) {
    unsafe {
        let watcher = &*(data as *const Watcher);
        pw_main_loop_quit(watcher.loop_);
    }
}

unsafe extern "C" fn on_registry_global(
    data: *mut c_void,
    id: u32,
    _permissions: u32,
    type_: *const c_char,
    _version: u32,
    props: *const SpaDict,
) {
    unsafe {
        if type_.is_null() {
            return;
        }
        let watcher = &mut *(data as *mut Watcher);
        let type_bytes = CStr::from_ptr(type_).to_bytes();
        if type_bytes == METADATA_TYPE.to_bytes() {
            let Some(name) = dict_lookup(props, b"metadata.name") else {
                return;
            };
            if name == b"default" && watcher.metadata.is_null() {
                let metadata = pw_registry_bind(
                    watcher.registry,
                    id,
                    METADATA_TYPE.as_ptr(),
                    PW_VERSION_METADATA,
                    0,
                );
                if !metadata.is_null() {
                    watcher.metadata = metadata;
                    watcher.metadata_id = id;
                    watcher.metadata_listener = zeroed_hook();
                    pw_proxy_add_object_listener(
                        metadata,
                        &mut watcher.metadata_listener,
                        &METADATA_EVENTS as *const PwMetadataEvents as *const c_void,
                        data,
                    );
                }
            }
            return;
        }
        if type_bytes == NODE_TYPE.to_bytes() {
            let Some(name) = dict_lookup(props, b"node.name") else {
                return;
            };
            let name = String::from_utf8_lossy(&name).into_owned();
            let is_sink = watcher.have_sink
                && watcher.sink_name.as_deref() == Some(name.as_str());
            watcher.nodes.push(NodeEntry {
                id,
                name,
            });
            if is_sink {
                bind_node(watcher, id);
            }
        }
    }
}

unsafe extern "C" fn on_registry_remove(data: *mut c_void, id: u32) {
    unsafe {
        let watcher = &mut *(data as *mut Watcher);
        if !watcher.metadata.is_null() && watcher.metadata_id == id {
            remove_hook(&mut watcher.metadata_listener);
            pw_proxy_destroy(watcher.metadata);
            watcher.metadata = null_mut();
            watcher.metadata_id = 0;
        }
        if !watcher.node.is_null() && watcher.node_id == id {
            unbind_node(watcher);
        }
        watcher.nodes.retain(|entry| entry.id != id);
    }
}

unsafe extern "C" fn on_node_param(
    data: *mut c_void,
    _seq: c_int,
    id: u32,
    index: u32,
    _next: u32,
    _param: *const c_void,
) {
    unsafe {
        let watcher = &mut *(data as *mut Watcher);
        if id != SPA_PARAM_PROPS || index != 0 {
            return;
        }
        if !watcher.param_seen {
            watcher.param_seen = true;
            return;
        }
        notify(watcher);
    }
}

unsafe extern "C" fn on_metadata_property(
    data: *mut c_void,
    _subject: u32,
    key: *const c_char,
    _type: *const c_char,
    value: *const c_char,
) -> c_int {
    unsafe {
        if key.is_null() || CStr::from_ptr(key).to_bytes() != b"default.audio.sink" {
            return 0;
        }
        let name = if value.is_null() {
            String::new()
        } else {
            let Ok(text) = CStr::from_ptr(value).to_str() else {
                return 0;
            };
            let Ok(parsed) = serde_json::from_str::<Value>(text) else {
                return 0;
            };
            match parsed.get("name").and_then(Value::as_str) {
                Some(name) => name.to_owned(),
                None => return 0,
            }
        };
        let watcher = &mut *(data as *mut Watcher);
        if !watcher.have_sink {
            watcher.have_sink = true;
            watcher.sink_name = Some(name);
        } else if watcher.sink_name.as_deref() != Some(name.as_str()) {
            watcher.sink_name = Some(name);
            notify(watcher);
        }
        bind_sink_node(watcher);
        0
    }
}

static CORE_EVENTS: PwCoreEvents = PwCoreEvents {
    version: 1,
    info: None,
    done: None,
    ping: None,
    error: Some(on_core_error),
    remove_id: None,
    bound_id: None,
    add_mem: None,
    remove_mem: None,
    bound_props: None,
};

static REGISTRY_EVENTS: PwRegistryEvents = PwRegistryEvents {
    version: 0,
    global: Some(on_registry_global),
    global_remove: Some(on_registry_remove),
};

static NODE_EVENTS: PwNodeEvents = PwNodeEvents {
    version: 0,
    info: None,
    param: Some(on_node_param),
};

static METADATA_EVENTS: PwMetadataEvents = PwMetadataEvents {
    version: 0,
    property: Some(on_metadata_property),
};

static PW_INIT: OnceLock<()> = OnceLock::new();
static STATE: OnceLock<WatchState> = OnceLock::new();
static STARTED: OnceLock<()> = OnceLock::new();

struct WatchState {
    alive: Arc<AtomicBool>,
    subscribers: Mutex<Vec<Sender<()>>>,
}

extern "C" fn on_pipewire_change(data: *mut c_void) {
    if data.is_null() {
        return;
    }
    let state = unsafe { &*(data as *const WatchState) };
    let mut subscribers = state
        .subscribers
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    subscribers.retain(|sender| sender.send(()).is_ok());
}

fn ensure_init() {
    PW_INIT.get_or_init(|| unsafe {
        let mut argc: c_int = 1;
        let mut args = [c"sharkshelld".as_ptr().cast_mut(), null_mut()];
        let mut argv = args.as_mut_ptr();
        pw_init(&mut argc, &mut argv);
    });
}

fn watch_session(cb: extern "C" fn(*mut c_void), cb_data: *mut c_void) -> c_int {
    unsafe {
        let loop_ = pw_main_loop_new(null());
        if loop_.is_null() {
            return -1;
        }
        let context = pw_context_new(pw_main_loop_get_loop(loop_), null_mut(), 0);
        if context.is_null() {
            pw_main_loop_destroy(loop_);
            return -1;
        }
        let core = pw_context_connect(context, null_mut(), 0);
        if core.is_null() {
            pw_context_destroy(context);
            pw_main_loop_destroy(loop_);
            return -1;
        }
        let watcher = Box::into_raw(Box::new(Watcher {
            cb,
            cb_data,
            loop_,
            registry: null_mut(),
            registry_listener: zeroed_hook(),
            core_listener: zeroed_hook(),
            metadata: null_mut(),
            metadata_listener: zeroed_hook(),
            metadata_id: 0,
            node: null_mut(),
            node_listener: zeroed_hook(),
            node_id: 0,
            param_seen: false,
            nodes: Vec::new(),
            sink_name: None,
            have_sink: false,
        }));
        pw_core_add_listener(
            core,
            &mut (*watcher).core_listener,
            &CORE_EVENTS,
            watcher as *mut c_void,
        );
        let registry = pw_core_get_registry(core, PW_VERSION_REGISTRY, 0);
        if registry.is_null() {
            remove_hook(&mut (*watcher).core_listener);
            pw_core_disconnect(core);
            pw_context_destroy(context);
            pw_main_loop_destroy(loop_);
            drop(Box::from_raw(watcher));
            return -1;
        }
        (*watcher).registry = registry;
        pw_registry_add_listener(
            registry,
            &mut (*watcher).registry_listener,
            &REGISTRY_EVENTS,
            watcher as *mut c_void,
        );
        let result = pw_main_loop_run(loop_);
        {
            let watcher = &mut *watcher;
            unbind_node(watcher);
            if !watcher.metadata.is_null() {
                remove_hook(&mut watcher.metadata_listener);
                pw_proxy_destroy(watcher.metadata);
                watcher.metadata = null_mut();
            }
            remove_hook(&mut watcher.registry_listener);
            remove_hook(&mut watcher.core_listener);
            watcher.nodes.clear();
        }
        pw_core_disconnect(core);
        pw_context_destroy(context);
        pw_main_loop_destroy(loop_);
        drop(Box::from_raw(watcher));
        result
    }
}

pub fn spawn_volume_watch() -> (Receiver<()>, Arc<AtomicBool>) {
    let state = STATE.get_or_init(|| WatchState {
        alive: Arc::new(AtomicBool::new(false)),
        subscribers: Mutex::new(Vec::new()),
    });
    let (sender, receiver) = mpsc::channel();
    state
        .subscribers
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .push(sender);
    STARTED.get_or_init(|| {
        let alive = state.alive.clone();
        thread::spawn(move || {
            ensure_init();
            loop {
                alive.store(true, Ordering::Relaxed);
                let result = watch_session(on_pipewire_change, state as *const WatchState as *mut c_void);
                alive.store(false, Ordering::Relaxed);
                let delay = if result == 0 { 500 } else { 1000 };
                thread::sleep(Duration::from_millis(delay));
            }
        });
    });
    (receiver, state.alive.clone())
}
