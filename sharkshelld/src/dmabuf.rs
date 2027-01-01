use std::cell::RefCell;
use std::os::fd::{AsRawFd, BorrowedFd};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use smithay_client_toolkit::dispatch2::Dispatch2;
use tiny_skia::{IntSize, Pixmap};
use wayland_client::globals::GlobalList;
use wayland_client::protocol::{wl_buffer, wl_surface};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::wp::linux_dmabuf::zv1::client::{
    zwp_linux_buffer_params_v1, zwp_linux_dmabuf_v1,
};

use crate::gpu::{self, Command, Filter, Scene};

pub(crate) const DRM_FORMAT_ABGR8888: u32 = 0x34324241;
pub(crate) const DRM_FORMAT_MOD_LINEAR: u64 = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DmabufFormat {
    pub format: u32,
    pub modifier: u64,
}

pub(crate) struct GlobalData {
    formats: Arc<Mutex<Vec<DmabufFormat>>>,
}

impl<S> Dispatch2<zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1, S> for GlobalData {
    fn event(
        &self,
        _state: &mut S,
        _proxy: &zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1,
        event: zwp_linux_dmabuf_v1::Event,
        _conn: &Connection,
        _qh: &QueueHandle<S>,
    ) {
        match event {
            zwp_linux_dmabuf_v1::Event::Format { format: _ } => {}
            zwp_linux_dmabuf_v1::Event::Modifier {
                format,
                modifier_hi,
                modifier_lo,
            } => {
                let modifier = (u64::from(modifier_hi) << 32) | u64::from(modifier_lo);
                if let Ok(mut formats) = self.formats.lock() {
                    if !formats
                        .iter()
                        .any(|entry| entry.format == format && entry.modifier == modifier)
                    {
                        formats.push(DmabufFormat { format, modifier });
                    }
                }
            }
            _ => {}
        }
    }
}

pub(crate) struct BufferData {
    released: Arc<AtomicBool>,
}

impl BufferData {
    fn new() -> Self {
        Self {
            released: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl<S> Dispatch2<wl_buffer::WlBuffer, S> for BufferData {
    fn event(
        &self,
        _state: &mut S,
        _proxy: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        _conn: &Connection,
        _qh: &QueueHandle<S>,
    ) {
        if let wl_buffer::Event::Release = event {
            self.released.store(true, Ordering::Release);
        }
    }
}

pub(crate) struct ParamsData;

impl<S> Dispatch2<zwp_linux_buffer_params_v1::ZwpLinuxBufferParamsV1, S> for ParamsData
where
    S: Dispatch<wl_buffer::WlBuffer, BufferData> + 'static,
{
    fn event(
        &self,
        _state: &mut S,
        _proxy: &zwp_linux_buffer_params_v1::ZwpLinuxBufferParamsV1,
        _event: zwp_linux_buffer_params_v1::Event,
        _conn: &Connection,
        _qh: &QueueHandle<S>,
    ) {
    }

    wayland_client::event_created_child!(S, zwp_linux_buffer_params_v1::ZwpLinuxBufferParamsV1, [
        zwp_linux_buffer_params_v1::EVT_CREATED_OPCODE => (wl_buffer::WlBuffer, BufferData::new())
    ]);
}

type Creator = dyn Fn(
    u32,
    u32,
    u32,
    u64,
    u32,
    u32,
    i32,
    Arc<AtomicBool>,
) -> wl_buffer::WlBuffer;

struct Inner {
    formats: Arc<Mutex<Vec<DmabufFormat>>>,
    creator: Rc<Creator>,
    broken: AtomicBool,
    logged: AtomicBool,
    _proxy: zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1,
}

#[derive(Clone)]
pub(crate) struct DmabufState {
    inner: Rc<Inner>,
}

thread_local! {
    static CURRENT: RefCell<Option<DmabufState>> = const { RefCell::new(None) };
}

pub(crate) fn current() -> Option<DmabufState> {
    CURRENT.with(|slot| slot.borrow().clone())
}

pub(crate) fn install<D>(globals: &GlobalList, qh: &QueueHandle<D>)
where
    D: Dispatch<zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1, GlobalData>
        + Dispatch<zwp_linux_buffer_params_v1::ZwpLinuxBufferParamsV1, ParamsData>
        + Dispatch<wl_buffer::WlBuffer, BufferData>
        + 'static,
{
    let formats = Arc::new(Mutex::new(Vec::new()));
    let proxy = globals
        .bind::<zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1, D, GlobalData>(
            qh,
            3..=3,
            GlobalData {
                formats: formats.clone(),
            },
        )
        .ok();
    let Some(proxy) = proxy else {
        CURRENT.with(|slot| *slot.borrow_mut() = None);
        return;
    };
    let creator_proxy = proxy.clone();
    let creator_qh = qh.clone();
    let creator: Rc<Creator> = Rc::new(
        move |width, height, format, modifier, stride, offset, fd, released| {
            let params = creator_proxy.create_params(&creator_qh, ParamsData);
            let borrowed = unsafe { BorrowedFd::borrow_raw(fd) };
            params.add(
                borrowed,
                0,
                offset,
                stride,
                (modifier >> 32) as u32,
                (modifier & 0xffff_ffff) as u32,
            );
            let buffer = params.create_immed(
                width as i32,
                height as i32,
                format,
                zwp_linux_buffer_params_v1::Flags::empty(),
                &creator_qh,
                BufferData { released },
            );
            params.destroy();
            buffer
        },
    );
    let state = DmabufState {
        inner: Rc::new(Inner {
            formats,
            creator,
            broken: AtomicBool::new(false),
            logged: AtomicBool::new(false),
            _proxy: proxy,
        }),
    };
    CURRENT.with(|slot| *slot.borrow_mut() = Some(state));
}

impl DmabufState {
    fn supports_target(&self) -> bool {
        let Ok(formats) = self.inner.formats.lock() else {
            return false;
        };
        formats.iter().any(|entry| {
            entry.format == DRM_FORMAT_ABGR8888 && entry.modifier == DRM_FORMAT_MOD_LINEAR
        })
    }

    fn available(&self) -> bool {
        let available = !self.inner.broken.load(Ordering::Acquire)
            && self.supports_target()
            && gpu::dmabuf_supported();
        if available && !self.inner.logged.swap(true, Ordering::Relaxed) {
            eprintln!("sharkshelld: dmabuf: active (ABGR8888 linear)");
        }
        available
    }

    fn fail(&self) {
        if !self.inner.broken.swap(true, Ordering::AcqRel) {
            eprintln!("sharkshelld: dmabuf: failed, falling back to wl_shm");
        }
    }

    fn create_buffer(
        &self,
        width: u32,
        height: u32,
        format: u32,
        modifier: u64,
        stride: u32,
        offset: u32,
        fd: i32,
        released: Arc<AtomicBool>,
    ) -> wl_buffer::WlBuffer {
        (self.inner.creator)(
            width, height, format, modifier, stride, offset, fd, released,
        )
    }
}

pub(crate) enum DmabufAcquire {
    Acquired(usize),
    Busy,
    Unavailable,
}

struct Slot {
    width: u32,
    height: u32,
    target: gpu::DmabufTarget,
    buffer: wl_buffer::WlBuffer,
    released: Arc<AtomicBool>,
    staging: Vec<u8>,
    swap: bool,
    rendered: bool,
    initialized: bool,
    attached: bool,
}

impl Slot {
    fn busy(&self) -> bool {
        self.attached && !self.released.load(Ordering::Acquire)
    }

    fn destroy(self) {
        self.buffer.destroy();
        gpu::destroy_dmabuf_target(self.target.key, self.target.epoch);
    }
}

pub(crate) struct DmabufBuffers {
    slots: [Option<Slot>; 2],
    retired: Vec<Slot>,
    next: usize,
}

impl DmabufBuffers {
    pub(crate) fn clear(&mut self) {
        for index in 0..2 {
            if let Some(slot) = self.slots[index].take() {
                if slot.busy() {
                    self.retired.push(slot);
                } else {
                    slot.destroy();
                }
            }
        }
        self.prune_retired();
    }

    pub(crate) fn new() -> Self {
        Self {
            slots: [None, None],
            retired: Vec::new(),
            next: 0,
        }
    }

    fn prune_retired(&mut self) {
        let mut keep = Vec::new();
        for slot in self.retired.drain(..) {
            if slot.busy() {
                keep.push(slot);
            } else {
                slot.destroy();
            }
        }
        self.retired = keep;
    }

    fn create_slot(
        &self,
        state: &DmabufState,
        width: u32,
        height: u32,
        swap: bool,
    ) -> Option<Slot> {
        let len = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        let target = gpu::create_dmabuf_target(width, height)?;
        let released = Arc::new(AtomicBool::new(false));
        let buffer = state.create_buffer(
            width,
            height,
            target.format,
            target.modifier,
            target.stride,
            target.offset,
            target.fd.as_raw_fd(),
            released.clone(),
        );
        Some(Slot {
            width,
            height,
            target,
            buffer,
            released,
            staging: vec![0u8; len],
            swap,
            rendered: false,
            initialized: false,
            attached: false,
        })
    }

    pub(crate) fn acquire(
        &mut self,
        state: &DmabufState,
        width: u32,
        height: u32,
        swap: bool,
    ) -> DmabufAcquire {
        self.prune_retired();
        if width == 0 || height == 0 || !state.available() {
            return DmabufAcquire::Unavailable;
        }
        let epoch = gpu::current_epoch();
        for index in 0..2 {
            let retire = matches!(
                self.slots[index].as_ref(),
                Some(slot)
                    if slot.width != width || slot.height != height || slot.target.epoch != epoch
            );
            if retire {
                if let Some(slot) = self.slots[index].take() {
                    if slot.busy() {
                        self.retired.push(slot);
                    } else {
                        slot.destroy();
                    }
                }
            }
        }
        for offset in 0..2 {
            let index = (self.next + offset) % 2;
            let Some(slot) = self.slots[index].as_mut() else {
                continue;
            };
            if !slot.busy() {
                slot.attached = false;
                slot.released.store(false, Ordering::Release);
                slot.rendered = false;
                self.next = (index + 1) % 2;
                return DmabufAcquire::Acquired(index);
            }
        }
        let empty = (0..2).find(|&index| self.slots[index].is_none());
        if let Some(index) = empty {
            let Some(slot) = self.create_slot(state, width, height, swap) else {
                state.fail();
                return DmabufAcquire::Unavailable;
            };
            self.slots[index] = Some(slot);
            self.next = (index + 1) % 2;
            return DmabufAcquire::Acquired(index);
        }
        DmabufAcquire::Busy
    }

    pub(crate) fn canvas(&mut self, index: usize) -> Option<&mut [u8]> {
        let slot = self.slots.get_mut(index)?.as_mut()?;
        slot.rendered = false;
        Some(slot.staging.as_mut_slice())
    }

    pub(crate) fn render_scene(&mut self, index: usize, scene: &Scene) -> bool {
        let Some(slot) = self.slots.get_mut(index).and_then(|slot| slot.as_mut()) else {
            return false;
        };
        if !gpu::render_scene_to_dmabuf(scene, &slot.target) {
            if let Some(state) = current() {
                state.fail();
            }
            return false;
        }
        slot.rendered = true;
        slot.initialized = true;
        true
    }

    pub(crate) fn slot_initialized(&self, index: usize) -> bool {
        self.slots
            .get(index)
            .and_then(|slot| slot.as_ref())
            .is_some_and(|slot| slot.initialized)
    }

    pub(crate) fn render_scene_partial(
        &mut self,
        index: usize,
        scene: &Scene,
        rects: &[(i32, i32, u32, u32)],
    ) -> bool {
        let Some(slot) = self.slots.get_mut(index).and_then(|slot| slot.as_mut()) else {
            return false;
        };
        if !slot.initialized {
            return false;
        }
        if !gpu::render_scene_to_dmabuf_partial(scene, &slot.target, rects) {
            if let Some(state) = current() {
                state.fail();
            }
            return false;
        }
        slot.rendered = true;
        true
    }

    pub(crate) fn attach(&mut self, index: usize, wl: &wl_surface::WlSurface) -> bool {
        self.prune_retired();
        let Some(slot) = self.slots.get_mut(index).and_then(|slot| slot.as_mut()) else {
            return false;
        };
        if !slot.rendered {
            let data = if slot.swap {
                let mut data = Vec::with_capacity(slot.staging.len());
                for px in slot.staging.chunks_exact(4) {
                    data.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                }
                data
            } else {
                slot.staging.clone()
            };
            let Some(size) = IntSize::from_wh(slot.width, slot.height) else {
                return false;
            };
            let Some(pixmap) = Pixmap::from_vec(data, size) else {
                return false;
            };
            let scene = Scene {
                commands: vec![Command::Pixmap {
                    x: 0.0,
                    y: 0.0,
                    w: slot.width as f32,
                    h: slot.height as f32,
                    pixmap: Rc::new(pixmap),
                    opacity: 1.0,
                    filter: Filter::Nearest,
                }],
            };
            if !gpu::render_scene_to_dmabuf(&scene, &slot.target) {
                if let Some(state) = current() {
                    state.fail();
                }
                return false;
            }
            slot.initialized = true;
        }
        slot.rendered = false;
        slot.attached = true;
        slot.released.store(false, Ordering::Release);
        wl.attach(Some(&slot.buffer), 0, 0);
        true
    }
}

impl Drop for DmabufBuffers {
    fn drop(&mut self) {
        for index in 0..2 {
            if let Some(slot) = self.slots[index].take() {
                slot.destroy();
            }
        }
        for slot in self.retired.drain(..) {
            slot.destroy();
        }
    }
}
