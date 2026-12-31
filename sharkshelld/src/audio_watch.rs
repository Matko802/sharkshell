use std::collections::{HashMap, HashSet};
use std::collections::VecDeque;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr::{null, null_mut};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

const PW_VERSION_REGISTRY: u32 = 3;
const PW_VERSION_NODE: u32 = 3;
const PW_VERSION_DEVICE: u32 = 3;
const PW_VERSION_LINK: u32 = 3;
const PW_VERSION_METADATA: u32 = 3;

const SPA_PARAM_PROPS: u32 = 2;
const SPA_PARAM_ROUTE: u32 = 13;

const SPA_TYPE_BOOL: u32 = 2;
const SPA_TYPE_ID: u32 = 3;
const SPA_TYPE_INT: u32 = 4;
const SPA_TYPE_FLOAT: u32 = 6;
const SPA_TYPE_ARRAY: u32 = 13;
const SPA_TYPE_OBJECT: u32 = 15;
const SPA_TYPE_OBJECT_PROPS: u32 = 0x40002;
const SPA_TYPE_OBJECT_PARAM_ROUTE: u32 = 0x40009;

const SPA_PROP_VOLUME: u32 = 65539;
const SPA_PROP_MUTE: u32 = 65540;
const SPA_PROP_CHANNEL_VOLUMES: u32 = 65544;

const SPA_PARAM_ROUTE_INDEX: u32 = 1;
const SPA_PARAM_ROUTE_DIRECTION: u32 = 2;
const SPA_PARAM_ROUTE_DEVICE: u32 = 3;
const SPA_PARAM_ROUTE_PROPS: u32 = 10;
const SPA_PARAM_ROUTE_SAVE: u32 = 13;

const METADATA_TYPE: &CStr = c"PipeWire:Interface:Metadata";
const NODE_TYPE: &CStr = c"PipeWire:Interface:Node";
const DEVICE_TYPE: &CStr = c"PipeWire:Interface:Device";
const LINK_TYPE: &CStr = c"PipeWire:Interface:Link";
const DEFAULT_SINK_KEY: &CStr = c"default.audio.sink";
const DEFAULT_SOURCE_KEY: &CStr = c"default.audio.source";
const CONFIGURED_SINK_KEY: &CStr = c"default.configured.audio.sink";
const CONFIGURED_SOURCE_KEY: &CStr = c"default.configured.audio.source";
const JSON_TYPE: &CStr = c"Spa:String:JSON";

#[derive(Clone, Debug, PartialEq)]
pub struct AudioStreamInfo {
    pub id: i64,
    pub name: String,
    pub level: f64,
    pub muted: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioDeviceInfo {
    pub id: i64,
    pub desc: String,
    pub is_default: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioSnapshot {
    pub vol: i32,
    pub muted: bool,
    pub mic_vol: i32,
    pub mic_muted: bool,
    pub streams: Vec<AudioStreamInfo>,
    pub sinks: Vec<AudioDeviceInfo>,
    pub sources: Vec<AudioDeviceInfo>,
    pub active_playback: bool,
    pub active_output_stream: bool,
}

impl Default for AudioSnapshot {
    fn default() -> Self {
        Self {
            vol: -1,
            muted: false,
            mic_vol: -1,
            mic_muted: false,
            streams: Vec::new(),
            sinks: Vec::new(),
            sources: Vec::new(),
            active_playback: false,
            active_output_stream: false,
        }
    }
}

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
struct SpaInterface {
    type_: *const c_char,
    version: u32,
    cb: SpaCallbacks,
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
struct PwNodeInfo {
    id: u32,
    max_input_ports: u32,
    max_output_ports: u32,
    change_mask: u64,
    n_input_ports: u32,
    n_output_ports: u32,
    state: c_int,
    error: *const c_char,
    props: *mut SpaDict,
    params: *const c_void,
    n_params: u32,
}

#[repr(C)]
struct PwNodeEvents {
    version: u32,
    info: Option<unsafe extern "C" fn(*mut c_void, *const PwNodeInfo)>,
    param: Option<unsafe extern "C" fn(*mut c_void, c_int, u32, u32, u32, *const c_void)>,
}

#[repr(C)]
struct PwDeviceEvents {
    version: u32,
    info: Option<unsafe extern "C" fn(*mut c_void, *const c_void)>,
    param: Option<unsafe extern "C" fn(*mut c_void, c_int, u32, u32, u32, *const c_void)>,
}

#[repr(C)]
struct PwLinkInfo {
    id: u32,
    output_node_id: u32,
    output_port_id: u32,
    input_node_id: u32,
    input_port_id: u32,
    change_mask: u64,
    state: c_int,
    error: *const c_char,
    format: *const c_void,
    props: *mut SpaDict,
}

#[repr(C)]
struct PwLinkEvents {
    version: u32,
    info: Option<unsafe extern "C" fn(*mut c_void, *const PwLinkInfo)>,
}

#[repr(C)]
struct PwMetadataEvents {
    version: u32,
    property: Option<
        unsafe extern "C" fn(*mut c_void, u32, *const c_char, *const c_char, *const c_char)
            -> c_int,
    >,
}

#[repr(C)]
struct PwObjectMethods {
    version: u32,
    add_listener: Option<
        unsafe extern "C" fn(*mut c_void, *mut SpaHook, *const c_void, *mut c_void) -> c_int,
    >,
    subscribe_params: Option<unsafe extern "C" fn(*mut c_void, *mut u32, u32) -> c_int>,
    enum_params: Option<
        unsafe extern "C" fn(*mut c_void, c_int, u32, u32, u32, *const c_void) -> c_int,
    >,
    set_param: Option<unsafe extern "C" fn(*mut c_void, u32, u32, *const c_void) -> c_int>,
}

#[repr(C)]
struct PwMetadataMethods {
    version: u32,
    add_listener: Option<
        unsafe extern "C" fn(*mut c_void, *mut SpaHook, *const c_void, *mut c_void) -> c_int,
    >,
    set_property: Option<
        unsafe extern "C" fn(
            *mut c_void,
            u32,
            *const c_char,
            *const c_char,
            *const c_char,
        ) -> c_int,
    >,
    clear: Option<unsafe extern "C" fn(*mut c_void) -> c_int>,
}

#[repr(C)]
struct PwLoop {
    system: *mut c_void,
    loop_: *mut c_void,
    control: *mut c_void,
    utils: *mut c_void,
    name: *const c_char,
}

#[repr(C)]
struct SpaLoopUtilsMethods {
    version: u32,
    add_io: *const c_void,
    update_io: *const c_void,
    add_idle: *const c_void,
    enable_idle: *const c_void,
    add_event: Option<
        unsafe extern "C" fn(
            *mut c_void,
            Option<unsafe extern "C" fn(*mut c_void, u64)>,
            *mut c_void,
        ) -> *mut c_void,
    >,
    signal_event: Option<unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int>,
    add_timer: *const c_void,
    update_timer: *const c_void,
    add_signal: *const c_void,
    destroy_source: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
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
    fn pw_proxy_add_object_listener(
        proxy: *mut c_void,
        listener: *mut SpaHook,
        funcs: *const c_void,
        data: *mut c_void,
    );
    fn pw_proxy_destroy(proxy: *mut c_void);
}

#[derive(Clone, Debug, Default)]
struct PropsState {
    channel_level: Option<f64>,
    soft_volume: Option<f64>,
    muted: Option<bool>,
    channels: u32,
}

impl PropsState {
    fn level(&self) -> Option<f64> {
        self.channel_level.or(self.soft_volume)
    }
}

#[derive(Clone, Debug, Default)]
struct PropsUpdate {
    channel_level: Option<f64>,
    soft_volume: Option<f64>,
    muted: Option<bool>,
    channels: Option<u32>,
}

impl PropsUpdate {
    fn apply(&self, state: &mut PropsState) {
        if let Some(channels) = self.channels {
            state.channels = channels;
        }
        if let Some(level) = self.channel_level {
            state.channel_level = Some(level);
        }
        if let Some(volume) = self.soft_volume {
            state.soft_volume = Some(volume);
        }
        if let Some(muted) = self.muted {
            state.muted = Some(muted);
        }
    }
}

#[derive(Clone, Debug, Default)]
struct RouteState {
    index: i32,
    direction: Option<u32>,
    device: i32,
    props: PropsState,
}

#[derive(Clone, Debug)]
struct NodeState {
    id: u32,
    media_class: String,
    name: String,
    description: String,
    app_name: String,
    media_name: String,
    device_id: u32,
    profile_device: Option<i32>,
    corked: bool,
    state: c_int,
    props: PropsState,
}

impl NodeState {
    fn new(id: u32, media_class: String) -> Self {
        Self {
            id,
            media_class,
            name: String::new(),
            description: String::new(),
            app_name: String::new(),
            media_name: String::new(),
            device_id: 0,
            profile_device: None,
            corked: false,
            state: 0,
            props: PropsState::default(),
        }
    }

    fn display_name(&self) -> String {
        if !self.app_name.is_empty() {
            self.app_name.clone()
        } else if !self.media_name.is_empty() {
            self.media_name.clone()
        } else if !self.name.is_empty() {
            self.name.clone()
        } else {
            "Application".to_string()
        }
    }
}

#[derive(Clone, Debug)]
struct DeviceState {
    routes: HashMap<i32, RouteState>,
}

#[derive(Clone, Debug)]
struct LinkState {
    output_node: Option<u32>,
    input_node: Option<u32>,
    state: c_int,
}

#[derive(Clone, Copy, Debug)]
enum PropWrite {
    Volume { channels: u32, linear: f32 },
    Mute(bool),
}

impl PropWrite {
    fn with_channels(self, channels: u32) -> Self {
        match self {
            PropWrite::Volume { linear, .. } => PropWrite::Volume {
                channels: if channels > 0 { channels } else { 2 },
                linear,
            },
            other => other,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum AudioCommand {
    SetSinkVolume(i32),
    SetSinkMute(bool),
    SetSourceVolume(i32),
    SetSourceMute(bool),
    SetStreamVolume(u32, i32),
    SetStreamMute(u32, bool),
    SetDefaultSink(u32),
    SetDefaultSource(u32),
    SetDefault(u32),
}

struct EventHandle {
    object: *mut c_void,
    source: *mut c_void,
    signal: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int,
}

unsafe impl Send for EventHandle {}

struct SharedState {
    subscribers: Mutex<Vec<Sender<()>>>,
    snapshot: Mutex<AudioSnapshot>,
    commands: Mutex<VecDeque<AudioCommand>>,
    event: Mutex<Option<EventHandle>>,
}

struct NodeProxy {
    watcher: *mut Watcher,
    id: u32,
    proxy: *mut c_void,
    listener: SpaHook,
}

struct DeviceProxy {
    watcher: *mut Watcher,
    id: u32,
    proxy: *mut c_void,
    listener: SpaHook,
}

struct LinkProxy {
    watcher: *mut Watcher,
    id: u32,
    proxy: *mut c_void,
    listener: SpaHook,
}

struct Watcher {
    state: *mut SharedState,
    loop_: *mut c_void,
    loop_utils_object: *mut c_void,
    destroy_source: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    event_source: *mut c_void,
    registry: *mut c_void,
    registry_listener: SpaHook,
    core_listener: SpaHook,
    metadata: *mut c_void,
    metadata_listener: SpaHook,
    metadata_id: u32,
    nodes: HashMap<u32, NodeState>,
    node_proxies: HashMap<u32, Box<NodeProxy>>,
    devices: HashMap<u32, DeviceState>,
    device_proxies: HashMap<u32, Box<DeviceProxy>>,
    links: HashMap<u32, LinkState>,
    link_proxies: HashMap<u32, Box<LinkProxy>>,
    default_sink: Option<String>,
    default_source: Option<String>,
    configured_sink: Option<String>,
    configured_source: Option<String>,
}

struct PodWriter {
    buf: Vec<u8>,
}

impl PodWriter {
    fn new() -> Self {
        Self { buf: Vec::new() }
    }

    fn align(&mut self) {
        while self.buf.len() % 8 != 0 {
            self.buf.push(0);
        }
    }

    fn u32(&mut self, value: u32) {
        self.buf.extend_from_slice(&value.to_le_bytes());
    }

    fn i32(&mut self, value: i32) {
        self.buf.extend_from_slice(&value.to_le_bytes());
    }

    fn f32(&mut self, value: f32) {
        self.buf.extend_from_slice(&value.to_le_bytes());
    }

    fn start_pod(&mut self, type_: u32) -> usize {
        self.align();
        let pos = self.buf.len();
        self.u32(0);
        self.u32(type_);
        pos
    }

    fn finish_pod(&mut self, pos: usize) {
        let body = (self.buf.len() - (pos + 8)) as u32;
        self.buf[pos..pos + 4].copy_from_slice(&body.to_le_bytes());
    }

    fn start_object(&mut self, object_type: u32, id: u32) -> usize {
        let pos = self.start_pod(SPA_TYPE_OBJECT);
        self.u32(object_type);
        self.u32(id);
        pos
    }

    fn finish_object(&mut self, pos: usize) {
        self.finish_pod(pos);
    }

    fn pod_bool(&mut self, value: bool) {
        let pos = self.start_pod(SPA_TYPE_BOOL);
        self.u32(if value { 1 } else { 0 });
        self.finish_pod(pos);
    }

    fn pod_int(&mut self, value: i32) {
        let pos = self.start_pod(SPA_TYPE_INT);
        self.i32(value);
        self.finish_pod(pos);
    }

    fn pod_array_floats(&mut self, values: &[f32]) {
        let pos = self.start_pod(SPA_TYPE_ARRAY);
        self.u32(4);
        self.u32(SPA_TYPE_FLOAT);
        for value in values {
            self.f32(*value);
        }
        self.finish_pod(pos);
    }

    fn prop_start(&mut self, key: u32) {
        self.align();
        self.u32(key);
        self.u32(0);
    }

    fn prop_bool(&mut self, key: u32, value: bool) {
        self.prop_start(key);
        self.pod_bool(value);
        self.align();
    }

    fn prop_int(&mut self, key: u32, value: i32) {
        self.prop_start(key);
        self.pod_int(value);
        self.align();
    }

    fn prop_array_floats(&mut self, key: u32, values: &[f32]) {
        self.prop_start(key);
        self.pod_array_floats(values);
        self.align();
    }

    fn write_props(&mut self, write: &PropWrite) {
        let pos = self.start_object(SPA_TYPE_OBJECT_PROPS, SPA_PARAM_PROPS);
        match write {
            PropWrite::Volume { channels, linear } => {
                let count = (*channels).max(1) as usize;
                let values = vec![*linear; count];
                self.prop_array_floats(SPA_PROP_CHANNEL_VOLUMES, &values);
            }
            PropWrite::Mute(muted) => {
                self.prop_bool(SPA_PROP_MUTE, *muted);
            }
        }
        self.finish_object(pos);
    }
}

fn build_props_pod(write: &PropWrite) -> Vec<u8> {
    let mut writer = PodWriter::new();
    writer.write_props(write);
    writer.buf
}

fn build_route_pod(index: i32, device: i32, write: &PropWrite) -> Vec<u8> {
    let mut writer = PodWriter::new();
    let pos = writer.start_object(SPA_TYPE_OBJECT_PARAM_ROUTE, SPA_PARAM_ROUTE);
    writer.prop_int(SPA_PARAM_ROUTE_INDEX, index);
    writer.prop_int(SPA_PARAM_ROUTE_DEVICE, device);
    writer.prop_start(SPA_PARAM_ROUTE_PROPS);
    writer.write_props(write);
    writer.align();
    writer.prop_bool(SPA_PARAM_ROUTE_SAVE, true);
    writer.finish_object(pos);
    writer.buf
}

unsafe fn read_u32(ptr: *const u8) -> u32 {
    unsafe { std::ptr::read_unaligned(ptr as *const u32) }
}

unsafe fn read_i32(ptr: *const u8) -> i32 {
    unsafe { std::ptr::read_unaligned(ptr as *const i32) }
}

unsafe fn read_f32(ptr: *const u8) -> f32 {
    unsafe { std::ptr::read_unaligned(ptr as *const f32) }
}

unsafe fn parse_props_pod(pod: *const c_void) -> PropsUpdate {
    let mut update = PropsUpdate::default();
    if pod.is_null() {
        return update;
    }
    unsafe {
        let base = pod as *const u8;
        let size = read_u32(base);
        let type_ = read_u32(base.add(4));
        if type_ != SPA_TYPE_OBJECT || size < 8 {
            return update;
        }
        let end = 8usize + size as usize;
        if end < 16 {
            return update;
        }
        let object_type = read_u32(base.add(8));
        if object_type != SPA_TYPE_OBJECT_PROPS {
            return update;
        }
        let mut offset = 16usize;
        while offset + 16 <= end {
            let prop = base.add(offset);
            let key = read_u32(prop);
            let value = prop.add(8);
            let value_size = read_u32(value);
            let value_type = read_u32(value.add(4));
            let value_body = offset + 16;
            if value_body + value_size as usize > end {
                break;
            }
            match key {
                SPA_PROP_VOLUME => {
                    if value_type == SPA_TYPE_FLOAT && value_size >= 4 {
                        update.soft_volume = Some(read_f32(base.add(value_body)) as f64);
                    }
                }
                SPA_PROP_MUTE => {
                    if value_type == SPA_TYPE_BOOL && value_size >= 4 {
                        update.muted = Some(read_u32(base.add(value_body)) != 0);
                    }
                }
                SPA_PROP_CHANNEL_VOLUMES => {
                    if value_type == SPA_TYPE_ARRAY && value_size >= 8 {
                        let child = base.add(value_body);
                        let child_size = read_u32(child);
                        let child_type = read_u32(child.add(4));
                        if child_size == 4 && child_type == SPA_TYPE_FLOAT {
                            let count = (value_size as usize - 8) / 4;
                            if count > 0 {
                                let first = read_f32(base.add(value_body + 8)) as f64;
                                update.channels = Some(count as u32);
                                update.channel_level = Some(first);
                            }
                        }
                    }
                }
                _ => {}
            }
            let next = (offset + 16 + value_size as usize + 7) & !7;
            if next <= offset {
                break;
            }
            offset = next;
        }
    }
    update
}

struct RouteUpdate {
    index: Option<i32>,
    direction: Option<u32>,
    device: Option<i32>,
    props: PropsUpdate,
}

unsafe fn parse_route_pod(pod: *const c_void) -> Option<RouteUpdate> {
    if pod.is_null() {
        return None;
    }
    unsafe {
        let base = pod as *const u8;
        let size = read_u32(base);
        let type_ = read_u32(base.add(4));
        if type_ != SPA_TYPE_OBJECT || size < 8 {
            return None;
        }
        let end = 8usize + size as usize;
        if end < 16 {
            return None;
        }
        let object_type = read_u32(base.add(8));
        if object_type != SPA_TYPE_OBJECT_PARAM_ROUTE {
            return None;
        }
        let mut update = RouteUpdate {
            index: None,
            direction: None,
            device: None,
            props: PropsUpdate::default(),
        };
        let mut offset = 16usize;
        while offset + 16 <= end {
            let prop = base.add(offset);
            let key = read_u32(prop);
            let value = prop.add(8);
            let value_size = read_u32(value);
            let value_type = read_u32(value.add(4));
            let value_body = offset + 16;
            if value_body + value_size as usize > end {
                break;
            }
            match key {
                SPA_PARAM_ROUTE_INDEX => {
                    if value_type == SPA_TYPE_INT && value_size >= 4 {
                        update.index = Some(read_i32(base.add(value_body)));
                    }
                }
                SPA_PARAM_ROUTE_DIRECTION => {
                    if value_type == SPA_TYPE_ID && value_size >= 4 {
                        update.direction = Some(read_u32(base.add(value_body)));
                    }
                }
                SPA_PARAM_ROUTE_DEVICE => {
                    if value_type == SPA_TYPE_INT && value_size >= 4 {
                        update.device = Some(read_i32(base.add(value_body)));
                    }
                }
                SPA_PARAM_ROUTE_PROPS => {
                    if value_type == SPA_TYPE_OBJECT {
                        update.props = parse_props_pod(base.add(offset + 8) as *const c_void);
                    }
                }
                _ => {}
            }
            let next = (offset + 16 + value_size as usize + 7) & !7;
            if next <= offset {
                break;
            }
            offset = next;
        }
        Some(update)
    }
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

fn dict_string(dict: *const SpaDict, key: &[u8]) -> Option<String> {
    unsafe { dict_lookup(dict, key) }.map(|value| String::from_utf8_lossy(&value).into_owned())
}

fn parse_i32_bytes(value: &[u8]) -> Option<i32> {
    std::str::from_utf8(value).ok()?.trim().parse::<i32>().ok()
}

fn parse_u32_bytes(value: &[u8]) -> Option<u32> {
    std::str::from_utf8(value).ok()?.trim().parse::<u32>().ok()
}

fn apply_node_dict(node: &mut NodeState, dict: *const SpaDict) {
    if dict.is_null() {
        return;
    }
    unsafe {
        if let Some(value) = dict_lookup(dict, b"media.class") {
            node.media_class = String::from_utf8_lossy(&value).into_owned();
        }
        if let Some(value) = dict_string(dict, b"node.name") {
            node.name = value;
        }
        if let Some(value) = dict_string(dict, b"node.description") {
            node.description = value;
        }
        if let Some(value) = dict_string(dict, b"application.name") {
            node.app_name = value;
        }
        if let Some(value) = dict_string(dict, b"media.name") {
            node.media_name = value;
        }
        if let Some(value) = dict_lookup(dict, b"device.id").and_then(|v| parse_u32_bytes(&v)) {
            node.device_id = value;
        }
        if let Some(value) =
            dict_lookup(dict, b"card.profile.device").and_then(|v| parse_i32_bytes(&v))
        {
            node.profile_device = Some(value);
        }
        node.corked = dict_lookup(dict, b"pulse.corked")
            .map(|value| value == b"true" || value == b"1")
            .unwrap_or(false);
    }
}

unsafe fn proxy_object_methods(proxy: *mut c_void) -> Option<(&'static SpaInterface, &'static PwObjectMethods)> {
    unsafe {
        if proxy.is_null() {
            return None;
        }
        let iface = &*(proxy as *const SpaInterface);
        if iface.cb.funcs.is_null() {
            return None;
        }
        let methods = &*(iface.cb.funcs as *const PwObjectMethods);
        Some((iface, methods))
    }
}

unsafe fn call_subscribe_params(proxy: *mut c_void, id: u32) {
    unsafe {
        let Some((iface, methods)) = proxy_object_methods(proxy) else {
            return;
        };
        let Some(subscribe) = methods.subscribe_params else {
            return;
        };
        let mut ids = [id];
        subscribe(iface.cb.data, ids.as_mut_ptr(), ids.len() as u32);
    }
}

unsafe fn call_set_param(proxy: *mut c_void, id: u32, param: *const c_void) -> c_int {
    unsafe {
        let Some((iface, methods)) = proxy_object_methods(proxy) else {
            return -1;
        };
        let Some(set_param) = methods.set_param else {
            return -1;
        };
        set_param(iface.cb.data, id, 0, param)
    }
}

unsafe fn call_metadata_set(
    proxy: *mut c_void,
    subject: u32,
    key: *const c_char,
    type_: *const c_char,
    value: *const c_char,
) -> c_int {
    unsafe {
        if proxy.is_null() {
            return -1;
        }
        let iface = &*(proxy as *const SpaInterface);
        if iface.cb.funcs.is_null() {
            return -1;
        }
        let methods = &*(iface.cb.funcs as *const PwMetadataMethods);
        let Some(set_property) = methods.set_property else {
            return -1;
        };
        set_property(iface.cb.data, subject, key, type_, value)
    }
}

fn route_for_node<'a>(watcher: &'a Watcher, node: &NodeState) -> Option<&'a RouteState> {
    let direction = match node.media_class.as_str() {
        "Audio/Source" => 0,
        "Audio/Sink" => 1,
        _ => return None,
    };
    if node.device_id == 0 {
        return None;
    }
    let profile_device = node.profile_device?;
    let device = watcher.devices.get(&node.device_id)?;
    if let Some(route) = device
        .routes
        .values()
        .filter(|route| route.device == profile_device && route.direction == Some(direction))
        .min_by_key(|route| route.index)
    {
        return Some(route);
    }
    device
        .routes
        .values()
        .filter(|route| route.device == profile_device)
        .min_by_key(|route| route.index)
}

fn resolve_default_node<'a>(
    watcher: &'a Watcher,
    media_class: &str,
    default_name: Option<&str>,
    configured_name: Option<&str>,
) -> Option<&'a NodeState> {
    let matches_class = |node: &&NodeState| node.media_class == media_class;
    if let Some(name) = default_name.filter(|name| !name.is_empty()) {
        if let Some(node) = watcher
            .nodes
            .values()
            .filter(matches_class)
            .find(|node| node.name == name)
        {
            return Some(node);
        }
    }
    if let Some(name) = configured_name.filter(|name| !name.is_empty()) {
        if let Some(node) = watcher
            .nodes
            .values()
            .filter(matches_class)
            .find(|node| node.name == name)
        {
            return Some(node);
        }
    }
    watcher
        .nodes
        .values()
        .filter(matches_class)
        .min_by_key(|node| node.id)
}

fn resolve_default_id(watcher: &Watcher, sink: bool) -> Option<u32> {
    if sink {
        resolve_default_node(
            watcher,
            "Audio/Sink",
            watcher.default_sink.as_deref(),
            watcher.configured_sink.as_deref(),
        )
        .map(|node| node.id)
    } else {
        resolve_default_node(
            watcher,
            "Audio/Source",
            watcher.default_source.as_deref(),
            watcher.configured_source.as_deref(),
        )
        .map(|node| node.id)
    }
}

fn volume_and_mute(watcher: &Watcher, id: Option<u32>, sink: bool) -> (i32, bool) {
    let Some(id) = id else {
        return (-1, false);
    };
    let Some(node) = watcher.nodes.get(&id) else {
        return (-1, false);
    };
    let route = route_for_node(watcher, node).map(|route| &route.props);
    let level = node
        .props
        .level()
        .or_else(|| route.and_then(|props| props.level()));
    let volume = match level {
        Some(level) if level.is_finite() => {
            if level > 0.0 {
                if sink {
                    sink_level_to_percent(level)
                } else {
                    (level.cbrt() * 100.0).round().clamp(0.0, 100.0) as i32
                }
            } else {
                0
            }
        }
        _ => -1,
    };
    let muted = node
        .props
        .muted
        .or_else(|| route.and_then(|props| props.muted))
        .unwrap_or(false);
    (volume, muted)
}

fn build_snapshot(watcher: &Watcher) -> AudioSnapshot {
    let default_sink_id = resolve_default_id(watcher, true);
    let default_source_id = resolve_default_id(watcher, false);
    let (vol, muted) = volume_and_mute(watcher, default_sink_id, true);
    let (mic_vol, mic_muted) = volume_and_mute(watcher, default_source_id, false);
    let active_link_nodes: HashSet<u32> = watcher
        .links
        .values()
        .filter(|link| link.state == 4)
        .filter_map(|link| link.output_node)
        .collect();
    let mut streams = Vec::new();
    let mut active_playback = false;
    let mut active_output_stream = false;
    for node in watcher.nodes.values() {
        if node.media_class != "Stream/Output/Audio" {
            continue;
        }
        let props = &node.props;
        if !node.corked
            && !node.name.starts_with("alsa_playback.")
            && !node.name.starts_with("alsa_capture.")
            && !node.name.contains("opencode")
            && node.state == 3
        {
            active_playback = true;
        }
        if !node.corked && active_link_nodes.contains(&node.id) {
            active_output_stream = true;
        }
        if (node.state == 2 || node.state == 3) && !node.corked && node.id != 0 {
            let level = match props.level() {
                Some(level) if level.is_finite() && level > 0.0 => {
                    level.cbrt().clamp(0.0, 1.0)
                }
                _ => 0.0,
            };
            streams.push(AudioStreamInfo {
                id: node.id as i64,
                name: node.display_name(),
                level,
                muted: props.muted.unwrap_or(false),
            });
        }
    }
    streams.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut sinks = Vec::new();
    let mut sources = Vec::new();
    for node in watcher.nodes.values() {
        if node.media_class == "Audio/Sink" {
            sinks.push(AudioDeviceInfo {
                id: node.id as i64,
                desc: if node.description.is_empty() {
                    node.name.clone()
                } else {
                    node.description.clone()
                },
                is_default: Some(node.id) == default_sink_id,
            });
        } else if node.media_class == "Audio/Source" {
            sources.push(AudioDeviceInfo {
                id: node.id as i64,
                desc: if node.description.is_empty() {
                    node.name.clone()
                } else {
                    node.description.clone()
                },
                is_default: Some(node.id) == default_source_id,
            });
        }
    }
    sinks.sort_by_key(|device| device.id);
    sources.sort_by_key(|device| device.id);
    AudioSnapshot {
        vol,
        muted,
        mic_vol,
        mic_muted,
        streams,
        sinks,
        sources,
        active_playback,
        active_output_stream,
    }
}

fn notify_subscribers(state: &SharedState) {
    let mut subscribers = state
        .subscribers
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    subscribers.retain(|sender| sender.send(()).is_ok());
}

fn publish(watcher: &Watcher) {
    let snapshot = build_snapshot(watcher);
    let state = unsafe { &*watcher.state };
    let changed = {
        let mut shared = state
            .snapshot
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if *shared != snapshot {
            *shared = snapshot;
            true
        } else {
            false
        }
    };
    if changed {
        notify_subscribers(state);
    }
}

fn apply_prop_write(props: &mut PropsState, write: &PropWrite) {
    match write {
        PropWrite::Volume { channels, linear } => {
            props.channels = *channels;
            props.channel_level = Some(*linear as f64);
        }
        PropWrite::Mute(muted) => {
            props.muted = Some(*muted);
        }
    }
}

unsafe fn write_node_property(
    watcher: &mut Watcher,
    node_id: u32,
    use_route: bool,
    write: PropWrite,
) -> bool {
    unsafe {
        let route_target = if use_route {
            let node = watcher.nodes.get(&node_id);
            node.and_then(|node| {
                route_for_node(watcher, node).map(|route| {
                    (
                        node.device_id,
                        route.index,
                        route.device,
                        route.props.channels,
                    )
                })
            })
        } else {
            None
        };
        if let Some((device_id, index, device, channels)) = route_target {
            let write = write.with_channels(channels);
            let Some(proxy) = watcher.device_proxies.get(&device_id).map(|entry| entry.proxy)
            else {
                return false;
            };
            let pod = build_route_pod(index, device, &write);
            if call_set_param(proxy, SPA_PARAM_ROUTE, pod.as_ptr() as *const c_void) < 0 {
                return false;
            }
            if let Some(device) = watcher.devices.get_mut(&device_id) {
                if let Some(route) = device.routes.get_mut(&index) {
                    apply_prop_write(&mut route.props, &write);
                }
            }
            if let Some(node) = watcher.nodes.get_mut(&node_id) {
                apply_prop_write(&mut node.props, &write);
            }
            return true;
        }
        let channels = watcher
            .nodes
            .get(&node_id)
            .map(|node| node.props.channels)
            .unwrap_or(0);
        let write = write.with_channels(channels);
        let Some(proxy) = watcher.node_proxies.get(&node_id).map(|entry| entry.proxy) else {
            return false;
        };
        let pod = build_props_pod(&write);
        if call_set_param(proxy, SPA_PARAM_PROPS, pod.as_ptr() as *const c_void) < 0 {
            return false;
        }
        if let Some(node) = watcher.nodes.get_mut(&node_id) {
            apply_prop_write(&mut node.props, &write);
        }
        true
    }
}

unsafe fn set_default_for(watcher: &mut Watcher, id: u32, sink: bool) -> bool {
    unsafe {
        let Some(node) = watcher.nodes.get(&id) else {
            return false;
        };
        let expected = if sink { "Audio/Sink" } else { "Audio/Source" };
        if node.media_class != expected {
            return false;
        }
        let name = node.name.clone();
        let value = json!({ "name": name }).to_string();
        let Ok(value) = CString::new(value) else {
            return false;
        };
        let configured_key = if sink {
            CONFIGURED_SINK_KEY
        } else {
            CONFIGURED_SOURCE_KEY
        };
        if call_metadata_set(
            watcher.metadata,
            0,
            configured_key.as_ptr(),
            JSON_TYPE.as_ptr(),
            value.as_ptr(),
        ) < 0
        {
            return false;
        }
        if sink {
            watcher.default_sink = Some(name.clone());
            watcher.configured_sink = Some(name);
        } else {
            watcher.default_source = Some(name.clone());
            watcher.configured_source = Some(name);
        }
        true
    }
}

const SINK_VOLUME_MAX: f32 = 0.3;
const SINK_VOLUME_EXPONENT: f32 = 1.5;

fn percent_linear(percent: i32) -> f32 {
    let value = percent.clamp(0, 100) as f32 / 100.0;
    value * value * value
}

fn sink_percent_linear(percent: i32) -> f32 {
    let value = percent.clamp(0, 100) as f32 / 100.0;
    SINK_VOLUME_MAX * value.powf(SINK_VOLUME_EXPONENT)
}

fn sink_level_to_percent(level: f64) -> i32 {
    if !level.is_finite() || level <= 0.0 {
        return 0;
    }
    let normalized = (level / SINK_VOLUME_MAX as f64).clamp(0.0, 1.0);
    (normalized.powf(1.0 / SINK_VOLUME_EXPONENT as f64) * 100.0)
        .round()
        .clamp(0.0, 100.0) as i32
}

unsafe fn apply_command(watcher: &mut Watcher, command: AudioCommand) {
    unsafe {
        match command {
            AudioCommand::SetSinkVolume(percent) => {
                if let Some(id) = resolve_default_id(watcher, true) {
                    write_node_property(
                        watcher,
                        id,
                        true,
                        PropWrite::Volume {
                            channels: 0,
                            linear: sink_percent_linear(percent),
                        },
                    );
                }
            }
            AudioCommand::SetSinkMute(muted) => {
                if let Some(id) = resolve_default_id(watcher, true) {
                    write_node_property(watcher, id, true, PropWrite::Mute(muted));
                }
            }
            AudioCommand::SetSourceVolume(percent) => {
                if let Some(id) = resolve_default_id(watcher, false) {
                    write_node_property(
                        watcher,
                        id,
                        true,
                        PropWrite::Volume {
                            channels: 0,
                            linear: percent_linear(percent),
                        },
                    );
                }
            }
            AudioCommand::SetSourceMute(muted) => {
                if let Some(id) = resolve_default_id(watcher, false) {
                    write_node_property(watcher, id, true, PropWrite::Mute(muted));
                }
            }
            AudioCommand::SetStreamVolume(id, percent) => {
                write_node_property(
                    watcher,
                    id,
                    false,
                    PropWrite::Volume {
                        channels: 0,
                        linear: percent_linear(percent),
                    },
                );
            }
            AudioCommand::SetStreamMute(id, muted) => {
                write_node_property(watcher, id, false, PropWrite::Mute(muted));
            }
            AudioCommand::SetDefaultSink(id) => {
                set_default_for(watcher, id, true);
            }
            AudioCommand::SetDefaultSource(id) => {
                set_default_for(watcher, id, false);
            }
            AudioCommand::SetDefault(id) => {
                let class = watcher
                    .nodes
                    .get(&id)
                    .map(|node| node.media_class.clone());
                match class.as_deref() {
                    Some("Audio/Sink") => {
                        set_default_for(watcher, id, true);
                    }
                    Some("Audio/Source") => {
                        set_default_for(watcher, id, false);
                    }
                    _ => {}
                }
            }
        }
    }
}

unsafe extern "C" fn on_loop_event(data: *mut c_void, _count: u64) {
    unsafe {
        if data.is_null() {
            return;
        }
        let watcher = &mut *(data as *mut Watcher);
        let state = &*watcher.state;
        let commands: Vec<AudioCommand> = {
            let mut queue = state
                .commands
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            queue.drain(..).collect()
        };
        for command in commands {
            apply_command(watcher, command);
        }
        publish(watcher);
    }
}

unsafe fn bind_node_proxy(watcher: &mut Watcher, id: u32) {
    unsafe {
        if watcher.node_proxies.contains_key(&id) {
            return;
        }
        let proxy = pw_registry_bind(
            watcher.registry,
            id,
            NODE_TYPE.as_ptr(),
            PW_VERSION_NODE,
            0,
        );
        if proxy.is_null() {
            return;
        }
        let entry = Box::into_raw(Box::new(NodeProxy {
            watcher: watcher as *mut Watcher,
            id,
            proxy,
            listener: zeroed_hook(),
        }));
        pw_node_add_listener(proxy, &mut (*entry).listener, &NODE_EVENTS, entry as *mut c_void);
        call_subscribe_params(proxy, SPA_PARAM_PROPS);
        watcher.node_proxies.insert(id, Box::from_raw(entry));
    }
}

unsafe fn bind_device_proxy(watcher: &mut Watcher, id: u32) {
    unsafe {
        if watcher.device_proxies.contains_key(&id) {
            return;
        }
        let proxy = pw_registry_bind(
            watcher.registry,
            id,
            DEVICE_TYPE.as_ptr(),
            PW_VERSION_DEVICE,
            0,
        );
        if proxy.is_null() {
            return;
        }
        let entry = Box::into_raw(Box::new(DeviceProxy {
            watcher: watcher as *mut Watcher,
            id,
            proxy,
            listener: zeroed_hook(),
        }));
        pw_proxy_add_object_listener(
            proxy,
            &mut (*entry).listener,
            &DEVICE_EVENTS as *const PwDeviceEvents as *const c_void,
            entry as *mut c_void,
        );
        call_subscribe_params(proxy, SPA_PARAM_ROUTE);
        watcher.device_proxies.insert(id, Box::from_raw(entry));
    }
}

unsafe fn bind_link_proxy(watcher: &mut Watcher, id: u32) {
    unsafe {
        if watcher.link_proxies.contains_key(&id) {
            return;
        }
        let proxy = pw_registry_bind(
            watcher.registry,
            id,
            LINK_TYPE.as_ptr(),
            PW_VERSION_LINK,
            0,
        );
        if proxy.is_null() {
            return;
        }
        let entry = Box::into_raw(Box::new(LinkProxy {
            watcher: watcher as *mut Watcher,
            id,
            proxy,
            listener: zeroed_hook(),
        }));
        pw_proxy_add_object_listener(
            proxy,
            &mut (*entry).listener,
            &LINK_EVENTS as *const PwLinkEvents as *const c_void,
            entry as *mut c_void,
        );
        watcher.link_proxies.insert(id, Box::from_raw(entry));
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
        if data.is_null() {
            return;
        }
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
        if type_.is_null() || data.is_null() {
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
                        watcher as *mut Watcher as *mut c_void,
                    );
                }
            }
            return;
        }
        if type_bytes == NODE_TYPE.to_bytes() {
            let Some(class) = dict_string(props, b"media.class") else {
                return;
            };
            if class != "Audio/Sink" && class != "Audio/Source" && class != "Stream/Output/Audio"
            {
                return;
            }
            let mut node = NodeState::new(id, class);
            apply_node_dict(&mut node, props);
            watcher.nodes.insert(id, node);
            bind_node_proxy(watcher, id);
            publish(watcher);
            return;
        }
        if type_bytes == DEVICE_TYPE.to_bytes() {
            if dict_string(props, b"media.class").as_deref() != Some("Audio/Device") {
                return;
            }
            if !watcher.devices.contains_key(&id) {
                watcher.devices.insert(
                    id,
                    DeviceState {
                        routes: HashMap::new(),
                    },
                );
            }
            bind_device_proxy(watcher, id);
            return;
        }
        if type_bytes == LINK_TYPE.to_bytes() {
            if !watcher.links.contains_key(&id) {
                watcher.links.insert(
                    id,
                    LinkState {
                        output_node: None,
                        input_node: None,
                        state: -2,
                    },
                );
            }
            bind_link_proxy(watcher, id);
        }
    }
}

unsafe fn remove_proxy_and_hook(proxy: *mut c_void, listener: &mut SpaHook) {
    unsafe {
        remove_hook(listener);
        pw_proxy_destroy(proxy);
    }
}

unsafe extern "C" fn on_registry_remove(data: *mut c_void, id: u32) {
    unsafe {
        if data.is_null() {
            return;
        }
        let watcher = &mut *(data as *mut Watcher);
        let mut changed = false;
        if !watcher.metadata.is_null() && watcher.metadata_id == id {
            remove_hook(&mut watcher.metadata_listener);
            pw_proxy_destroy(watcher.metadata);
            watcher.metadata = null_mut();
            watcher.metadata_id = 0;
            watcher.default_sink = None;
            watcher.default_source = None;
            watcher.configured_sink = None;
            watcher.configured_source = None;
            changed = true;
        }
        if let Some(mut entry) = watcher.node_proxies.remove(&id) {
            remove_proxy_and_hook(entry.proxy, &mut entry.listener);
            watcher.nodes.remove(&id);
            changed = true;
        } else if watcher.nodes.remove(&id).is_some() {
            changed = true;
        }
        if let Some(mut entry) = watcher.device_proxies.remove(&id) {
            remove_proxy_and_hook(entry.proxy, &mut entry.listener);
            watcher.devices.remove(&id);
            changed = true;
        } else if watcher.devices.remove(&id).is_some() {
            changed = true;
        }
        if let Some(mut entry) = watcher.link_proxies.remove(&id) {
            remove_proxy_and_hook(entry.proxy, &mut entry.listener);
            watcher.links.remove(&id);
            changed = true;
        } else if watcher.links.remove(&id).is_some() {
            changed = true;
        }
        if changed {
            publish(watcher);
        }
    }
}

unsafe extern "C" fn on_node_info(data: *mut c_void, info: *const PwNodeInfo) {
    unsafe {
        if data.is_null() || info.is_null() {
            return;
        }
        let (watcher_ptr, id) = {
            let proxy = &*(data as *const NodeProxy);
            (proxy.watcher, proxy.id)
        };
        let watcher = &mut *watcher_ptr;
        let info = &*info;
        if let Some(node) = watcher.nodes.get_mut(&id) {
            node.state = info.state;
            apply_node_dict(node, info.props);
        }
        publish(watcher);
    }
}

unsafe extern "C" fn on_node_param(
    data: *mut c_void,
    _seq: c_int,
    id: u32,
    _index: u32,
    _next: u32,
    param: *const c_void,
) {
    unsafe {
        if data.is_null() || id != SPA_PARAM_PROPS {
            return;
        }
        let (watcher_ptr, node_id) = {
            let proxy = &*(data as *const NodeProxy);
            (proxy.watcher, proxy.id)
        };
        let watcher = &mut *watcher_ptr;
        let update = parse_props_pod(param);
        if let Some(node) = watcher.nodes.get_mut(&node_id) {
            update.apply(&mut node.props);
        }
        publish(watcher);
    }
}

unsafe extern "C" fn on_device_param(
    data: *mut c_void,
    _seq: c_int,
    id: u32,
    _index: u32,
    _next: u32,
    param: *const c_void,
) {
    unsafe {
        if data.is_null() || id != SPA_PARAM_ROUTE {
            return;
        }
        let (watcher_ptr, device_id) = {
            let proxy = &*(data as *const DeviceProxy);
            (proxy.watcher, proxy.id)
        };
        let watcher = &mut *watcher_ptr;
        let Some(update) = parse_route_pod(param) else {
            return;
        };
        let Some(index) = update.index else {
            return;
        };
        if let Some(device) = watcher.devices.get_mut(&device_id) {
            let route = device.routes.entry(index).or_insert_with(|| RouteState {
                index,
                direction: update.direction,
                device: update.device.unwrap_or(-1),
                props: PropsState::default(),
            });
            if let Some(direction) = update.direction {
                route.direction = Some(direction);
            }
            if let Some(route_device) = update.device {
                route.device = route_device;
            }
            update.props.apply(&mut route.props);
        }
        publish(watcher);
    }
}

unsafe extern "C" fn on_link_info(data: *mut c_void, info: *const PwLinkInfo) {
    unsafe {
        if data.is_null() || info.is_null() {
            return;
        }
        let (watcher_ptr, id) = {
            let proxy = &*(data as *const LinkProxy);
            (proxy.watcher, proxy.id)
        };
        let watcher = &mut *watcher_ptr;
        let info = &*info;
        let output_node = if info.output_node_id != 0 {
            Some(info.output_node_id)
        } else {
            dict_lookup(info.props, b"link.output.node").and_then(|v| parse_u32_bytes(&v))
        };
        let input_node = if info.input_node_id != 0 {
            Some(info.input_node_id)
        } else {
            dict_lookup(info.props, b"link.input.node").and_then(|v| parse_u32_bytes(&v))
        };
        if let Some(link) = watcher.links.get_mut(&id) {
            link.output_node = output_node;
            link.input_node = input_node;
            link.state = info.state;
        }
        publish(watcher);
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
        if data.is_null() || key.is_null() {
            return 0;
        }
        let watcher = &mut *(data as *mut Watcher);
        let key_bytes = CStr::from_ptr(key).to_bytes();
        let relevant = key_bytes == DEFAULT_SINK_KEY.to_bytes()
            || key_bytes == DEFAULT_SOURCE_KEY.to_bytes()
            || key_bytes == CONFIGURED_SINK_KEY.to_bytes()
            || key_bytes == CONFIGURED_SOURCE_KEY.to_bytes();
        if !relevant {
            return 0;
        }
        let parsed = if value.is_null() {
            None
        } else {
            CStr::from_ptr(value)
                .to_str()
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(text).ok())
                .and_then(|value| {
                    value
                        .get("name")
                        .and_then(Value::as_str)
                        .map(|name| name.to_owned())
                })
        };
        if key_bytes == DEFAULT_SINK_KEY.to_bytes() {
            watcher.default_sink = parsed;
        } else if key_bytes == DEFAULT_SOURCE_KEY.to_bytes() {
            watcher.default_source = parsed;
        } else if key_bytes == CONFIGURED_SINK_KEY.to_bytes() {
            watcher.configured_sink = parsed;
        } else if key_bytes == CONFIGURED_SOURCE_KEY.to_bytes() {
            watcher.configured_source = parsed;
        }
        publish(watcher);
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
    info: Some(on_node_info),
    param: Some(on_node_param),
};

static DEVICE_EVENTS: PwDeviceEvents = PwDeviceEvents {
    version: 0,
    info: None,
    param: Some(on_device_param),
};

static LINK_EVENTS: PwLinkEvents = PwLinkEvents {
    version: 0,
    info: Some(on_link_info),
};

static METADATA_EVENTS: PwMetadataEvents = PwMetadataEvents {
    version: 0,
    property: Some(on_metadata_property),
};

static PW_INIT: OnceLock<()> = OnceLock::new();
static STATE: OnceLock<SharedState> = OnceLock::new();
static STARTED: OnceLock<()> = OnceLock::new();

fn shared_state() -> &'static SharedState {
    STATE.get_or_init(|| SharedState {
        subscribers: Mutex::new(Vec::new()),
        snapshot: Mutex::new(AudioSnapshot::default()),
        commands: Mutex::new(VecDeque::new()),
        event: Mutex::new(None),
    })
}

fn ensure_init() {
    PW_INIT.get_or_init(|| unsafe {
        let mut argc: c_int = 1;
        let mut args = [c"sharkshelld".as_ptr().cast_mut(), null_mut()];
        let mut argv = args.as_mut_ptr();
        pw_init(&mut argc, &mut argv);
    });
}

unsafe fn cleanup_watcher(watcher: &mut Watcher) {
    unsafe {
        if !watcher.metadata.is_null() {
            remove_hook(&mut watcher.metadata_listener);
            pw_proxy_destroy(watcher.metadata);
            watcher.metadata = null_mut();
            watcher.metadata_id = 0;
        }
        for (_, mut entry) in watcher.node_proxies.drain() {
            remove_hook(&mut entry.listener);
            pw_proxy_destroy(entry.proxy);
        }
        for (_, mut entry) in watcher.device_proxies.drain() {
            remove_hook(&mut entry.listener);
            pw_proxy_destroy(entry.proxy);
        }
        for (_, mut entry) in watcher.link_proxies.drain() {
            remove_hook(&mut entry.listener);
            pw_proxy_destroy(entry.proxy);
        }
        remove_hook(&mut watcher.registry_listener);
        remove_hook(&mut watcher.core_listener);
        watcher.nodes.clear();
        watcher.devices.clear();
        watcher.links.clear();
    }
}

unsafe fn watch_session(state: *mut SharedState) -> c_int {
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
        let pw_loop = pw_main_loop_get_loop(loop_) as *const PwLoop;
        let utils = (*pw_loop).utils;
        if utils.is_null() {
            pw_core_disconnect(core);
            pw_context_destroy(context);
            pw_main_loop_destroy(loop_);
            return -1;
        }
        let utils_iface = &*(utils as *const SpaInterface);
        if utils_iface.cb.funcs.is_null() {
            pw_core_disconnect(core);
            pw_context_destroy(context);
            pw_main_loop_destroy(loop_);
            return -1;
        }
        let utils_methods = &*(utils_iface.cb.funcs as *const SpaLoopUtilsMethods);
        let Some(add_event) = utils_methods.add_event else {
            pw_core_disconnect(core);
            pw_context_destroy(context);
            pw_main_loop_destroy(loop_);
            return -1;
        };
        let Some(signal_event) = utils_methods.signal_event else {
            pw_core_disconnect(core);
            pw_context_destroy(context);
            pw_main_loop_destroy(loop_);
            return -1;
        };
        let watcher = Box::into_raw(Box::new(Watcher {
            state,
            loop_,
            loop_utils_object: utils_iface.cb.data,
            destroy_source: utils_methods.destroy_source,
            event_source: null_mut(),
            registry: null_mut(),
            registry_listener: zeroed_hook(),
            core_listener: zeroed_hook(),
            metadata: null_mut(),
            metadata_listener: zeroed_hook(),
            metadata_id: 0,
            nodes: HashMap::new(),
            node_proxies: HashMap::new(),
            devices: HashMap::new(),
            device_proxies: HashMap::new(),
            links: HashMap::new(),
            link_proxies: HashMap::new(),
            default_sink: None,
            default_source: None,
            configured_sink: None,
            configured_source: None,
        }));
        pw_core_add_listener(
            core,
            &mut (*watcher).core_listener,
            &CORE_EVENTS,
            watcher as *mut c_void,
        );
        let registry = pw_core_get_registry(core, PW_VERSION_REGISTRY, 0);
        if registry.is_null() {
            cleanup_watcher(&mut *watcher);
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
        let event_source = add_event(
            utils_iface.cb.data,
            Some(on_loop_event),
            watcher as *mut c_void,
        );
        if event_source.is_null() {
            cleanup_watcher(&mut *watcher);
            pw_core_disconnect(core);
            pw_context_destroy(context);
            pw_main_loop_destroy(loop_);
            drop(Box::from_raw(watcher));
            return -1;
        }
        (*watcher).event_source = event_source;
        {
            let state = &*state;
            let mut event = state
                .event
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            *event = Some(EventHandle {
                object: utils_iface.cb.data,
                source: event_source,
                signal: signal_event,
            });
        }
        publish(&*watcher);
        {
            let state = &*state;
            let has_commands = !state
                .commands
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .is_empty();
            if has_commands {
                let event = state
                    .event
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                if let Some(handle) = event.as_ref() {
                    (handle.signal)(handle.object, handle.source);
                }
            }
        }
        let result = pw_main_loop_run(loop_);
        {
            let state = &*state;
            let mut event = state
                .event
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            *event = None;
        }
        if let Some(destroy_source) = (*watcher).destroy_source {
            destroy_source((*watcher).loop_utils_object, (*watcher).event_source);
        }
        cleanup_watcher(&mut *watcher);
        pw_core_disconnect(core);
        pw_context_destroy(context);
        pw_main_loop_destroy(loop_);
        drop(Box::from_raw(watcher));
        result
    }
}

fn ensure_started() {
    let _ = shared_state();
    STARTED.get_or_init(|| {
        thread::spawn(move || {
            ensure_init();
            let state = shared_state();
            let state_ptr = state as *const SharedState as *mut SharedState;
            loop {
                let result = unsafe { watch_session(state_ptr) };
                let delay = if result == 0 { 500 } else { 1000 };
                thread::sleep(Duration::from_millis(delay));
            }
        });
    });
}

pub fn snapshot() -> AudioSnapshot {
    let state = shared_state();
    ensure_started();
    state
        .snapshot
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

pub fn spawn_volume_watch() -> Receiver<()> {
    let state = shared_state();
    let (sender, receiver) = mpsc::channel();
    state
        .subscribers
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .push(sender);
    ensure_started();
    receiver
}

fn optimistic_default(state: &SharedState, command: AudioCommand) -> bool {
    let changed = {
        let mut snapshot = state
            .snapshot
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        match command {
            AudioCommand::SetDefaultSink(id) => {
                let id = id as i64;
                let mut changed = false;
                for device in &mut snapshot.sinks {
                    let next = device.id == id;
                    if device.is_default != next {
                        device.is_default = next;
                        changed = true;
                    }
                }
                changed
            }
            AudioCommand::SetDefaultSource(id) => {
                let id = id as i64;
                let mut changed = false;
                for device in &mut snapshot.sources {
                    let next = device.id == id;
                    if device.is_default != next {
                        device.is_default = next;
                        changed = true;
                    }
                }
                changed
            }
            AudioCommand::SetDefault(id) => {
                let id = id as i64;
                let mut changed = false;
                if snapshot.sinks.iter().any(|device| device.id == id) {
                    for device in &mut snapshot.sinks {
                        let next = device.id == id;
                        if device.is_default != next {
                            device.is_default = next;
                            changed = true;
                        }
                    }
                } else if snapshot.sources.iter().any(|device| device.id == id) {
                    for device in &mut snapshot.sources {
                        let next = device.id == id;
                        if device.is_default != next {
                            device.is_default = next;
                            changed = true;
                        }
                    }
                }
                changed
            }
            _ => false,
        }
    };
    if changed {
        notify_subscribers(state);
    }
    changed
}

fn queue_command(command: AudioCommand) -> bool {
    let state = shared_state();
    ensure_started();
    optimistic_default(state, command);
    state
        .commands
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .push_back(command);
    let event = state
        .event
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if let Some(handle) = event.as_ref() {
        unsafe {
            (handle.signal)(handle.object, handle.source);
        }
    }
    true
}

pub fn set_sink_volume(percent: i32) -> bool {
    queue_command(AudioCommand::SetSinkVolume(percent.clamp(0, 100)))
}

pub fn set_sink_mute(muted: bool) -> bool {
    queue_command(AudioCommand::SetSinkMute(muted))
}

pub fn set_source_volume(percent: i32) -> bool {
    queue_command(AudioCommand::SetSourceVolume(percent.clamp(0, 100)))
}

pub fn set_source_mute(muted: bool) -> bool {
    queue_command(AudioCommand::SetSourceMute(muted))
}

pub fn set_stream_volume(id: i64, percent: i32) -> bool {
    let Ok(id) = u32::try_from(id) else {
        return false;
    };
    queue_command(AudioCommand::SetStreamVolume(
        id,
        percent.clamp(0, 100),
    ))
}

pub fn set_stream_mute(id: i64, muted: bool) -> bool {
    let Ok(id) = u32::try_from(id) else {
        return false;
    };
    queue_command(AudioCommand::SetStreamMute(id, muted))
}

pub fn set_default_sink(id: i64) -> bool {
    let Ok(id) = u32::try_from(id) else {
        return false;
    };
    queue_command(AudioCommand::SetDefaultSink(id))
}

pub fn set_default_source(id: i64) -> bool {
    let Ok(id) = u32::try_from(id) else {
        return false;
    };
    queue_command(AudioCommand::SetDefaultSource(id))
}

pub fn set_default(id: i64) -> bool {
    let Ok(id) = u32::try_from(id) else {
        return false;
    };
    queue_command(AudioCommand::SetDefault(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sink_volume_curve_compresses_low_and_high_end() {
        assert_eq!(sink_percent_linear(0), 0.0);
        assert!((sink_percent_linear(100) - SINK_VOLUME_MAX).abs() < 0.0001);
        assert!(sink_percent_linear(15) > percent_linear(15));
        assert!(sink_percent_linear(65) < percent_linear(65));
    }

    #[test]
    fn sink_volume_curve_round_trips() {
        for percent in 0..=100 {
            let linear = sink_percent_linear(percent) as f64;
            let back = sink_level_to_percent(linear);
            assert!((back - percent).abs() <= 1, "{percent} -> {back}");
        }
    }
}
