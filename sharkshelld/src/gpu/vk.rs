use std::collections::HashMap;
use std::ffi::CStr;
use std::os::fd::{FromRawFd, OwnedFd};
use std::ptr;
use std::slice;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::ThreadId;

use ash::vk;
use tiny_skia::Pixmap;

use super::prepare::{vertex_bytes, DrawTexture, PreparedScene, Vertex};
use super::scene::{Scene, TextureKey};

const TARGET_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
const DRM_FORMAT_ABGR8888: u32 = 0x34324241;
const DRM_FORMAT_MOD_LINEAR: u64 = 0;

static NEXT_DMABUF_ID: AtomicU64 = AtomicU64::new(1);

struct Context {
    _entry: ash::Entry,
    instance: ash::Instance,
    device: ash::Device,
    queue: vk::Queue,
    queue_family: u32,
    memory_properties: vk::PhysicalDeviceMemoryProperties,
    max_tex: u32,
    device_name: String,
    external_memory_fd: Option<ash::khr::external_memory_fd::Device>,
    drm_modifier: Option<ash::ext::image_drm_format_modifier::Device>,
    dmabuf_supported: bool,
}

impl Drop for Context {
    fn drop(&mut self) {
        unsafe {
            let _ = self.device.device_wait_idle();
            self.device.destroy_device(None);
            self.instance.destroy_instance(None);
        }
    }
}

struct HostBuffer {
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    capacity: u64,
    mapped: *mut u8,
}

impl HostBuffer {
    fn write(&self, data: &[u8]) {
        self.write_at(0, data);
    }

    fn write_at(&self, offset: u64, data: &[u8]) {
        if offset.saturating_add(data.len() as u64) > self.capacity {
            return;
        }
        unsafe {
            ptr::copy_nonoverlapping(data.as_ptr(), self.mapped.add(offset as usize), data.len());
        }
    }
}

struct Atlas {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    descriptor_set: vk::DescriptorSet,
    width: u32,
    height: u32,
    layout: vk::ImageLayout,
}

#[derive(Clone, Copy)]
enum UploadTarget {
    Atlas(u64),
    Retained(TextureKey),
}

struct UploadJob {
    target: UploadTarget,
    width: u32,
    height: u32,
    offset: u64,
}

struct PassUploads {
    atlas_generation: u64,
    jobs: Vec<UploadJob>,
}

const STAGE_ALIGN: u64 = 256;
const MAX_RETAINED: usize = 48;

struct Target {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    framebuffer: vk::Framebuffer,
}

struct DmabufTarget {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    framebuffer: vk::Framebuffer,
    partial_framebuffer: vk::Framebuffer,
    width: u32,
    height: u32,
}

pub(super) struct ExportTarget {
    pub key: u64,
    pub format: u32,
    pub modifier: u64,
    pub stride: u32,
    pub offset: u32,
    pub fd: OwnedFd,
}

pub struct Renderer {
    ctx: Context,
    command_pool: vk::CommandPool,
    command_buffer: vk::CommandBuffer,
    fence: vk::Fence,
    descriptor_set_layout: vk::DescriptorSetLayout,
    descriptor_pool: vk::DescriptorPool,
    sampler: vk::Sampler,
    pipeline_layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    render_pass: vk::RenderPass,
    partial_pipeline: vk::Pipeline,
    partial_render_pass: vk::RenderPass,
    atlases: HashMap<u64, Atlas>,
    retained: HashMap<TextureKey, Atlas>,
    atlas_stage: Option<HostBuffer>,
    vertex_buffer: Option<HostBuffer>,
    targets: HashMap<(u32, u32), Target>,
    dmabuf_targets: HashMap<u64, DmabufTarget>,
    readback: Option<HostBuffer>,
    prepared: HashMap<ThreadId, PreparedScene>,
}

unsafe impl Send for Renderer {}

impl Context {
    fn find_memory_type(
        &self,
        type_bits: u32,
        required: vk::MemoryPropertyFlags,
        preferred: vk::MemoryPropertyFlags,
    ) -> Option<u32> {
        let mut fallback = None;
        for index in 0..self.memory_properties.memory_type_count {
            let bit = 1u32 << index;
            if type_bits & bit == 0 {
                continue;
            }
            let props = self.memory_properties.memory_types[index as usize].property_flags;
            if !props.contains(required) {
                continue;
            }
            if props.contains(preferred) {
                return Some(index);
            }
            if fallback.is_none() {
                fallback = Some(index);
            }
        }
        fallback
    }

    unsafe fn create_buffer(
        &self,
        size: u64,
        usage: vk::BufferUsageFlags,
        required: vk::MemoryPropertyFlags,
        preferred: vk::MemoryPropertyFlags,
    ) -> Result<(vk::Buffer, vk::DeviceMemory, u64), String> {
        let info = vk::BufferCreateInfo::default()
            .size(size.max(1))
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let buffer = unsafe { self.device.create_buffer(&info, None) }
            .map_err(|err| format!("create buffer: {}", err))?;
        let requirements = unsafe { self.device.get_buffer_memory_requirements(buffer) };
        let Some(memory_type) = self.find_memory_type(
            requirements.memory_type_bits,
            required,
            preferred,
        ) else {
            unsafe { self.device.destroy_buffer(buffer, None) };
            return Err("no buffer memory type".to_string());
        };
        let alloc = vk::MemoryAllocateInfo::default()
            .allocation_size(requirements.size)
            .memory_type_index(memory_type);
        let memory = match unsafe { self.device.allocate_memory(&alloc, None) } {
            Ok(memory) => memory,
            Err(err) => {
                unsafe { self.device.destroy_buffer(buffer, None) };
                return Err(format!("allocate buffer memory: {}", err));
            }
        };
        if let Err(err) = unsafe { self.device.bind_buffer_memory(buffer, memory, 0) } {
            unsafe {
                self.device.free_memory(memory, None);
                self.device.destroy_buffer(buffer, None);
            }
            return Err(format!("bind buffer memory: {}", err));
        }
        Ok((buffer, memory, requirements.size))
    }

    unsafe fn create_image(
        &self,
        width: u32,
        height: u32,
        usage: vk::ImageUsageFlags,
    ) -> Result<(vk::Image, vk::DeviceMemory), String> {
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(TARGET_FORMAT)
            .extent(vk::Extent3D {
                width,
                height,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        let image = unsafe { self.device.create_image(&info, None) }
            .map_err(|err| format!("create image: {}", err))?;
        let requirements = unsafe { self.device.get_image_memory_requirements(image) };
        let Some(memory_type) = self.find_memory_type(
            requirements.memory_type_bits,
            vk::MemoryPropertyFlags::empty(),
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
        ) else {
            unsafe { self.device.destroy_image(image, None) };
            return Err("no image memory type".to_string());
        };
        let alloc = vk::MemoryAllocateInfo::default()
            .allocation_size(requirements.size)
            .memory_type_index(memory_type);
        let memory = match unsafe { self.device.allocate_memory(&alloc, None) } {
            Ok(memory) => memory,
            Err(err) => {
                unsafe { self.device.destroy_image(image, None) };
                return Err(format!("allocate image memory: {}", err));
            }
        };
        if let Err(err) = unsafe { self.device.bind_image_memory(image, memory, 0) } {
            unsafe {
                self.device.free_memory(memory, None);
                self.device.destroy_image(image, None);
            }
            return Err(format!("bind image memory: {}", err));
        }
        Ok((image, memory))
    }

    unsafe fn create_image_view(&self, image: vk::Image) -> Result<vk::ImageView, String> {
        let range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .base_mip_level(0)
            .level_count(1)
            .base_array_layer(0)
            .layer_count(1);
        let info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(TARGET_FORMAT)
            .components(vk::ComponentMapping {
                r: vk::ComponentSwizzle::IDENTITY,
                g: vk::ComponentSwizzle::IDENTITY,
                b: vk::ComponentSwizzle::IDENTITY,
                a: vk::ComponentSwizzle::IDENTITY,
            })
            .subresource_range(range);
        unsafe { self.device.create_image_view(&info, None) }
            .map_err(|err| format!("create image view: {}", err))
    }
}

fn parse_device_name(props: &vk::PhysicalDeviceProperties) -> String {
    unsafe { CStr::from_ptr(props.device_name.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

fn is_software_device(name: &str, props: &vk::PhysicalDeviceProperties) -> bool {
    if props.device_type == vk::PhysicalDeviceType::CPU {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    lower.contains("llvmpipe")
        || lower.contains("lavapipe")
        || lower.contains("softpipe")
        || lower.contains("swiftshader")
        || lower.contains("software")
}

unsafe fn query_dmabuf_support(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
) -> bool {
    unsafe {
        let mut external = vk::PhysicalDeviceExternalImageFormatInfo::default()
            .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
        let mut modifier = vk::PhysicalDeviceImageDrmFormatModifierInfoEXT::default()
            .drm_format_modifier(DRM_FORMAT_MOD_LINEAR)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let info = vk::PhysicalDeviceImageFormatInfo2::default()
            .format(TARGET_FORMAT)
            .ty(vk::ImageType::TYPE_2D)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
            .push_next(&mut external)
            .push_next(&mut modifier);
        let mut ext_props = vk::ExternalImageFormatProperties::default();
        let mut props = vk::ImageFormatProperties2::default().push_next(&mut ext_props);
        if instance
            .get_physical_device_image_format_properties2(physical_device, &info, &mut props)
            .is_err()
        {
            return false;
        }
        let memory = ext_props.external_memory_properties;
        memory
            .external_memory_features
            .contains(vk::ExternalMemoryFeatureFlags::EXPORTABLE)
            && memory
                .compatible_handle_types
                .contains(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT)
    }
}

unsafe fn device_has_dmabuf_extensions(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
) -> bool {
    let Ok(extensions) = (unsafe {
        instance.enumerate_device_extension_properties(physical_device)
    }) else {
        return false;
    };
    let names = [
        vk::KHR_EXTERNAL_MEMORY_FD_NAME,
        vk::EXT_EXTERNAL_MEMORY_DMA_BUF_NAME,
        vk::EXT_IMAGE_DRM_FORMAT_MODIFIER_NAME,
    ];
    names.iter().all(|name| {
        extensions.iter().any(|extension| unsafe {
            CStr::from_ptr(extension.extension_name.as_ptr()) == *name
        })
    })
}

fn create_context(allow_software: bool) -> Result<Context, String> {
    unsafe {
        let entry = ash::Entry::load().map_err(|err| format!("load vulkan: {}", err))?;
        let app_info = vk::ApplicationInfo::default()
            .application_name(c"sharkshelld")
            .engine_name(c"sharkshelld")
            .api_version(vk::API_VERSION_1_1);
        let instance_info = vk::InstanceCreateInfo::default().application_info(&app_info);
        let instance = entry
            .create_instance(&instance_info, None)
            .map_err(|err| format!("create instance: {}", err))?;
        let devices = match instance.enumerate_physical_devices() {
            Ok(devices) => devices,
            Err(err) => {
                instance.destroy_instance(None);
                return Err(format!("enumerate devices: {}", err));
            }
        };
        let mut candidates = Vec::new();
        for physical_device in devices {
            let props = instance.get_physical_device_properties(physical_device);
            let name = parse_device_name(&props);
            if !allow_software && is_software_device(&name, &props) {
                continue;
            }
            let families = instance.get_physical_device_queue_family_properties(physical_device);
            let queue_family = families.iter().enumerate().find_map(|(index, family)| {
                if family.queue_count > 0 && family.queue_flags.contains(vk::QueueFlags::GRAPHICS)
                {
                    Some(index as u32)
                } else {
                    None
                }
            });
            let Some(queue_family) = queue_family else {
                continue;
            };
            let score = match props.device_type {
                vk::PhysicalDeviceType::DISCRETE_GPU => 4,
                vk::PhysicalDeviceType::INTEGRATED_GPU => 3,
                vk::PhysicalDeviceType::VIRTUAL_GPU => 2,
                vk::PhysicalDeviceType::CPU => 1,
                _ => 0,
            };
            let max_tex = props.limits.max_image_dimension2_d.max(1);
            let dmabuf_supported = device_has_dmabuf_extensions(&instance, physical_device)
                && query_dmabuf_support(&instance, physical_device);
            candidates.push((
                score,
                physical_device,
                queue_family,
                name,
                max_tex,
                dmabuf_supported,
            ));
        }
        candidates.sort_by_key(|entry| std::cmp::Reverse(entry.0));
        let mut last_error = "no suitable vulkan device".to_string();
        for (_, physical_device, queue_family, name, max_tex, dmabuf_supported) in candidates {
            let priorities = [1.0f32];
            let queue_info = vk::DeviceQueueCreateInfo::default()
                .queue_family_index(queue_family)
                .queue_priorities(&priorities);
            let extension_names: Vec<*const i8> = if dmabuf_supported {
                vec![
                    vk::KHR_EXTERNAL_MEMORY_FD_NAME.as_ptr(),
                    vk::EXT_EXTERNAL_MEMORY_DMA_BUF_NAME.as_ptr(),
                    vk::EXT_IMAGE_DRM_FORMAT_MODIFIER_NAME.as_ptr(),
                ]
            } else {
                Vec::new()
            };
            let device_info = vk::DeviceCreateInfo::default()
                .queue_create_infos(slice::from_ref(&queue_info))
                .enabled_extension_names(&extension_names);
            let mut used_dmabuf = dmabuf_supported;
            let device = match instance.create_device(physical_device, &device_info, None) {
                Ok(device) => device,
                Err(err) if dmabuf_supported => {
                    used_dmabuf = false;
                    let fallback_info =
                        vk::DeviceCreateInfo::default().queue_create_infos(slice::from_ref(&queue_info));
                    match instance.create_device(physical_device, &fallback_info, None) {
                        Ok(device) => device,
                        Err(fallback_err) => {
                            last_error = format!(
                                "create device {}: {} ({})",
                                name, err, fallback_err
                            );
                            continue;
                        }
                    }
                }
                Err(err) => {
                    last_error = format!("create device {}: {}", name, err);
                    continue;
                }
            };
            let queue = device.get_device_queue(queue_family, 0);
            let memory_properties = instance.get_physical_device_memory_properties(physical_device);
            let external_memory_fd = used_dmabuf
                .then(|| ash::khr::external_memory_fd::Device::new(&instance, &device));
            let drm_modifier = used_dmabuf.then(|| {
                ash::ext::image_drm_format_modifier::Device::new(&instance, &device)
            });
            return Ok(Context {
                _entry: entry,
                instance,
                device,
                queue,
                queue_family,
                memory_properties,
                max_tex,
                device_name: name,
                external_memory_fd,
                drm_modifier,
                dmabuf_supported: used_dmabuf,
            });
        }
        instance.destroy_instance(None);
        Err(last_error)
    }
}

unsafe fn create_host_buffer(
    ctx: &Context,
    size: u64,
    usage: vk::BufferUsageFlags,
    preferred: vk::MemoryPropertyFlags,
) -> Result<HostBuffer, String> {
    let (buffer, memory, capacity) = unsafe {
        ctx.create_buffer(
            size,
            usage,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
            vk::MemoryPropertyFlags::HOST_VISIBLE
                | vk::MemoryPropertyFlags::HOST_COHERENT
                | preferred,
        )
    }?;
    let mapped = match unsafe {
        ctx.device.map_memory(
            memory,
            0,
            capacity,
            vk::MemoryMapFlags::empty(),
        )
    } {
        Ok(mapped) => mapped as *mut u8,
        Err(err) => {
            unsafe {
                ctx.device.free_memory(memory, None);
                ctx.device.destroy_buffer(buffer, None);
            }
            return Err(format!("map buffer memory: {}", err));
        }
    };
    Ok(HostBuffer {
        buffer,
        memory,
        capacity,
        mapped,
    })
}

unsafe fn destroy_host_buffer(ctx: &Context, buffer: Option<HostBuffer>) {
    if let Some(buffer) = buffer {
        unsafe {
            ctx.device.unmap_memory(buffer.memory);
            ctx.device.destroy_buffer(buffer.buffer, None);
            ctx.device.free_memory(buffer.memory, None);
        }
    }
}

fn shader_words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .chunks_exact(4)
        .map(|chunk| u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect()
}

unsafe fn create_shader_module(
    device: &ash::Device,
    bytes: &[u8],
) -> Result<vk::ShaderModule, String> {
    let words = shader_words(bytes);
    let info = vk::ShaderModuleCreateInfo::default().code(&words);
    unsafe { device.create_shader_module(&info, None) }
        .map_err(|err| format!("create shader module: {}", err))
}

unsafe fn create_render_pass(device: &ash::Device) -> Result<vk::RenderPass, String> {
    let attachment = vk::AttachmentDescription::default()
        .format(TARGET_FORMAT)
        .samples(vk::SampleCountFlags::TYPE_1)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::STORE)
        .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
        .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
        .final_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL);
    let color_ref = vk::AttachmentReference {
        attachment: 0,
        layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
    };
    let subpass = vk::SubpassDescription::default()
        .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
        .color_attachments(slice::from_ref(&color_ref));
    let dependency = vk::SubpassDependency {
        src_subpass: vk::SUBPASS_EXTERNAL,
        dst_subpass: 0,
        src_stage_mask: vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
        dst_stage_mask: vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
        src_access_mask: vk::AccessFlags::empty(),
        dst_access_mask: vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
        dependency_flags: vk::DependencyFlags::empty(),
    };
    let info = vk::RenderPassCreateInfo::default()
        .attachments(slice::from_ref(&attachment))
        .subpasses(slice::from_ref(&subpass))
        .dependencies(slice::from_ref(&dependency));
    unsafe { device.create_render_pass(&info, None) }
        .map_err(|err| format!("create render pass: {}", err))
}

unsafe fn create_partial_render_pass(device: &ash::Device) -> Result<vk::RenderPass, String> {
    let attachment = vk::AttachmentDescription::default()
        .format(TARGET_FORMAT)
        .samples(vk::SampleCountFlags::TYPE_1)
        .load_op(vk::AttachmentLoadOp::LOAD)
        .store_op(vk::AttachmentStoreOp::STORE)
        .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
        .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
        .initial_layout(vk::ImageLayout::GENERAL)
        .final_layout(vk::ImageLayout::GENERAL);
    let color_ref = vk::AttachmentReference {
        attachment: 0,
        layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
    };
    let subpass = vk::SubpassDescription::default()
        .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
        .color_attachments(slice::from_ref(&color_ref));
    let dependency = vk::SubpassDependency {
        src_subpass: vk::SUBPASS_EXTERNAL,
        dst_subpass: 0,
        src_stage_mask: vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
        dst_stage_mask: vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
        src_access_mask: vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
        dst_access_mask: vk::AccessFlags::COLOR_ATTACHMENT_READ
            | vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
        dependency_flags: vk::DependencyFlags::empty(),
    };
    let info = vk::RenderPassCreateInfo::default()
        .attachments(slice::from_ref(&attachment))
        .subpasses(slice::from_ref(&subpass))
        .dependencies(slice::from_ref(&dependency));
    unsafe { device.create_render_pass(&info, None) }
        .map_err(|err| format!("create partial render pass: {}", err))
}

unsafe fn create_pipeline(
    device: &ash::Device,
    render_pass: vk::RenderPass,
    layout: vk::PipelineLayout,
) -> Result<vk::Pipeline, String> {
    let vertex_bytes = include_bytes!(concat!(env!("OUT_DIR"), "/shader.vert.spv"));
    let fragment_bytes = include_bytes!(concat!(env!("OUT_DIR"), "/shader.frag.spv"));
    let vertex_module = unsafe { create_shader_module(device, vertex_bytes) }?;
    let fragment_module = match unsafe { create_shader_module(device, fragment_bytes) } {
        Ok(module) => module,
        Err(err) => {
            unsafe { device.destroy_shader_module(vertex_module, None) };
            return Err(err);
        }
    };
    let entry_vertex = c"vs_main";
    let entry_fragment = c"fs_main";
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(vertex_module)
            .name(entry_vertex),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(fragment_module)
            .name(entry_fragment),
    ];
    let binding = vk::VertexInputBindingDescription {
        binding: 0,
        stride: std::mem::size_of::<Vertex>() as u32,
        input_rate: vk::VertexInputRate::VERTEX,
    };
    let attributes = [
        vk::VertexInputAttributeDescription {
            location: 0,
            binding: 0,
            format: vk::Format::R32G32_SFLOAT,
            offset: 0,
        },
        vk::VertexInputAttributeDescription {
            location: 1,
            binding: 0,
            format: vk::Format::R32G32_SFLOAT,
            offset: 8,
        },
        vk::VertexInputAttributeDescription {
            location: 2,
            binding: 0,
            format: vk::Format::R32G32B32A32_SFLOAT,
            offset: 16,
        },
        vk::VertexInputAttributeDescription {
            location: 3,
            binding: 0,
            format: vk::Format::R32G32B32A32_SFLOAT,
            offset: 32,
        },
        vk::VertexInputAttributeDescription {
            location: 4,
            binding: 0,
            format: vk::Format::R32G32B32A32_SFLOAT,
            offset: 48,
        },
        vk::VertexInputAttributeDescription {
            location: 5,
            binding: 0,
            format: vk::Format::R32G32B32A32_SFLOAT,
            offset: 64,
        },
        vk::VertexInputAttributeDescription {
            location: 6,
            binding: 0,
            format: vk::Format::R32G32B32A32_SFLOAT,
            offset: 80,
        },
        vk::VertexInputAttributeDescription {
            location: 7,
            binding: 0,
            format: vk::Format::R32G32B32A32_SFLOAT,
            offset: 96,
        },
        vk::VertexInputAttributeDescription {
            location: 8,
            binding: 0,
            format: vk::Format::R32G32B32A32_SFLOAT,
            offset: 112,
        },
        vk::VertexInputAttributeDescription {
            location: 9,
            binding: 0,
            format: vk::Format::R32G32B32A32_SFLOAT,
            offset: 128,
        },
        vk::VertexInputAttributeDescription {
            location: 10,
            binding: 0,
            format: vk::Format::R32G32B32A32_SFLOAT,
            offset: 144,
        },
    ];
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
        .vertex_binding_descriptions(slice::from_ref(&binding))
        .vertex_attribute_descriptions(&attributes);
    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST)
        .primitive_restart_enable(false);
    let viewport_state = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let rasterization = vk::PipelineRasterizationStateCreateInfo::default()
        .depth_clamp_enable(false)
        .rasterizer_discard_enable(false)
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .depth_bias_enable(false)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1)
        .sample_shading_enable(false)
        .alpha_to_coverage_enable(false)
        .alpha_to_one_enable(false);
    let blend_attachment = vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(true)
        .src_color_blend_factor(vk::BlendFactor::ONE)
        .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        .color_blend_op(vk::BlendOp::ADD)
        .src_alpha_blend_factor(vk::BlendFactor::ONE)
        .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        .alpha_blend_op(vk::BlendOp::ADD)
        .color_write_mask(vk::ColorComponentFlags::RGBA);
    let color_blend = vk::PipelineColorBlendStateCreateInfo::default()
        .logic_op_enable(false)
        .logic_op(vk::LogicOp::COPY)
        .attachments(slice::from_ref(&blend_attachment));
    let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic_state = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
    let pipeline_info = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport_state)
        .rasterization_state(&rasterization)
        .multisample_state(&multisample)
        .color_blend_state(&color_blend)
        .dynamic_state(&dynamic_state)
        .layout(layout)
        .render_pass(render_pass)
        .subpass(0);
    let result = unsafe {
        device.create_graphics_pipelines(
            vk::PipelineCache::null(),
            slice::from_ref(&pipeline_info),
            None,
        )
    };
    unsafe {
        device.destroy_shader_module(fragment_module, None);
        device.destroy_shader_module(vertex_module, None);
    }
    match result {
        Ok(pipelines) => pipelines
            .into_iter()
            .next()
            .ok_or_else(|| "no pipeline created".to_string()),
        Err((_, err)) => Err(format!("create graphics pipeline: {}", err)),
    }
}

impl Renderer {
    pub fn new(allow_software: bool) -> Result<Self, String> {
        let ctx = create_context(allow_software)?;
        unsafe {
            let render_pass = create_render_pass(&ctx.device)?;
            let partial_render_pass = create_partial_render_pass(&ctx.device)?;
            let binding0 = vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT);
            let binding1 = vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT);
            let bindings = [binding0, binding1];
            let descriptor_layout_info =
                vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
            let descriptor_set_layout = ctx
                .device
                .create_descriptor_set_layout(&descriptor_layout_info, None)
                .map_err(|err| format!("create descriptor layout: {}", err))?;
            let pipeline_layout_info = vk::PipelineLayoutCreateInfo::default()
                .set_layouts(slice::from_ref(&descriptor_set_layout));
            let pipeline_layout = ctx
                .device
                .create_pipeline_layout(&pipeline_layout_info, None)
                .map_err(|err| format!("create pipeline layout: {}", err))?;
            let pipeline = create_pipeline(&ctx.device, render_pass, pipeline_layout)?;
            let partial_pipeline =
                create_pipeline(&ctx.device, partial_render_pass, pipeline_layout)?;
            let sampler_info = vk::SamplerCreateInfo::default()
                .mag_filter(vk::Filter::LINEAR)
                .min_filter(vk::Filter::LINEAR)
                .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
                .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                .anisotropy_enable(false)
                .compare_enable(false)
                .min_lod(0.0)
                .max_lod(0.0)
                .unnormalized_coordinates(false);
            let sampler = ctx
                .device
                .create_sampler(&sampler_info, None)
                .map_err(|err| format!("create sampler: {}", err))?;
            let pool_size = vk::DescriptorPoolSize {
                ty: vk::DescriptorType::SAMPLED_IMAGE,
                descriptor_count: 64,
            };
            let pool_size2 = vk::DescriptorPoolSize {
                ty: vk::DescriptorType::SAMPLER,
                descriptor_count: 64,
            };
            let sizes = [pool_size, pool_size2];
            let pool_info = vk::DescriptorPoolCreateInfo::default()
                .max_sets(64)
                .pool_sizes(&sizes);
            let descriptor_pool = ctx
                .device
                .create_descriptor_pool(&pool_info, None)
                .map_err(|err| format!("create descriptor pool: {}", err))?;
            let command_pool_info = vk::CommandPoolCreateInfo::default()
                .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
                .queue_family_index(ctx.queue_family);
            let command_pool = ctx
                .device
                .create_command_pool(&command_pool_info, None)
                .map_err(|err| format!("create command pool: {}", err))?;
            let command_alloc = vk::CommandBufferAllocateInfo::default()
                .command_pool(command_pool)
                .level(vk::CommandBufferLevel::PRIMARY)
                .command_buffer_count(1);
            let command_buffer = ctx
                .device
                .allocate_command_buffers(&command_alloc)
                .map_err(|err| format!("allocate command buffer: {}", err))?
                .into_iter()
                .next()
                .ok_or_else(|| "no command buffer".to_string())?;
            let fence = ctx
                .device
                .create_fence(&vk::FenceCreateInfo::default(), None)
                .map_err(|err| format!("create fence: {}", err))?;
            Ok(Renderer {
                ctx,
                command_pool,
                command_buffer,
                fence,
                descriptor_set_layout,
                descriptor_pool,
                sampler,
                pipeline_layout,
                pipeline,
                render_pass,
                partial_pipeline,
                partial_render_pass,
                atlases: HashMap::new(),
                retained: HashMap::new(),
                atlas_stage: None,
                vertex_buffer: None,
                targets: HashMap::new(),
                dmabuf_targets: HashMap::new(),
                readback: None,
                prepared: HashMap::new(),
            })
        }
    }

    pub fn device_name(&self) -> &str {
        &self.ctx.device_name
    }

    pub fn trim(&mut self) {
        self.prepared.clear();
        unsafe {
            let _ = self.ctx.device.device_wait_idle();
            for (_, atlas) in std::mem::take(&mut self.atlases) {
                self.destroy_atlas(atlas);
            }
            for (_, texture) in std::mem::take(&mut self.retained) {
                self.destroy_atlas(texture);
            }
        }
    }

    pub fn dmabuf_supported(&self) -> bool {
        self.ctx.dmabuf_supported
    }

    fn prepare_and_run<F>(
        &mut self,
        scene: &Scene,
        width: u32,
        height: u32,
        run: F,
    ) -> Result<(), String>
    where
        F: FnOnce(&mut Self, &PreparedScene, u32, u32) -> Result<(), String>,
    {
        if width == 0 || height == 0 {
            return Err("zero target".to_string());
        }
        let key = std::thread::current().id();
        let mut prepared = self.prepared.remove(&key).unwrap_or_default();
        let previous_generation = prepared.atlas_generation;
        if let Err(err) = prepared.prepare_size(scene, width, height, self.ctx.max_tex, MAX_RETAINED) {
            self.prepared.insert(key, prepared);
            return Err(err);
        }
        if prepared.atlas_generation != previous_generation {
            if let Some(old) = self.atlases.remove(&previous_generation) {
                unsafe {
                    self.destroy_atlas(old);
                }
            }
        }
        let result = run(self, &prepared, width, height);
        prepared.textures.clear();
        self.prepared.insert(key, prepared);
        result
    }

    pub fn render(&mut self, scene: &Scene, pixmap: &mut Pixmap) -> Result<(), String> {
        let width = pixmap.width();
        let height = pixmap.height();
        self.prepare_and_run(scene, width, height, |this, prepared, width, height| {
            this.render_prepared(prepared, pixmap, width, height)
        })
    }

    unsafe fn prepare_pass(&mut self, prepared: &PreparedScene) -> Result<PassUploads, String> {
        unsafe {
            let generation = prepared.atlas_generation;
            let upload_atlas = !self.atlases.contains_key(&generation);
            if upload_atlas {
                self.ensure_atlas(generation, prepared.atlas_w, prepared.atlas_h)?;
            }
            let used: Vec<TextureKey> = prepared.textures.iter().map(|source| source.key).collect();
            let stale: Vec<TextureKey> = self
                .retained
                .keys()
                .copied()
                .filter(|key| used.iter().any(|used| used.id == key.id && used != key))
                .collect();
            for key in stale {
                if let Some(old) = self.retained.remove(&key) {
                    self.destroy_atlas(old);
                }
            }
            let missing = prepared
                .textures
                .iter()
                .filter(|source| {
                    !self.retained.get(&source.key).is_some_and(|texture| {
                        texture.width == source.pixmap.width()
                            && texture.height == source.pixmap.height()
                    })
                })
                .count();
            if self.retained.len() + missing > MAX_RETAINED {
                let stale: Vec<TextureKey> = self
                    .retained
                    .keys()
                    .copied()
                    .filter(|key| !used.contains(key))
                    .collect();
                for key in stale {
                    if self.retained.len() + missing <= MAX_RETAINED {
                        break;
                    }
                    if let Some(old) = self.retained.remove(&key) {
                        self.destroy_atlas(old);
                    }
                }
            }
            let mut uploads: Vec<(TextureKey, bool)> = Vec::new();
            for source in &prepared.textures {
                let needs_upload = self.ensure_retained(
                    source.key,
                    source.pixmap.width(),
                    source.pixmap.height(),
                )?;
                uploads.push((source.key, needs_upload));
            }
            let mut jobs = Vec::new();
            let mut offset = 0u64;
            if upload_atlas {
                jobs.push(UploadJob {
                    target: UploadTarget::Atlas(generation),
                    width: prepared.atlas_w,
                    height: prepared.atlas_h,
                    offset,
                });
                offset += prepared.atlas_w as u64 * prepared.atlas_h as u64 * 4;
            }
            for (source, (key, needs_upload)) in prepared.textures.iter().zip(uploads) {
                if !needs_upload {
                    continue;
                }
                let aligned = (offset + STAGE_ALIGN - 1) / STAGE_ALIGN * STAGE_ALIGN;
                jobs.push(UploadJob {
                    target: UploadTarget::Retained(key),
                    width: source.pixmap.width(),
                    height: source.pixmap.height(),
                    offset: aligned,
                });
                offset = aligned
                    + source.pixmap.width() as u64 * source.pixmap.height() as u64 * 4;
            }
            if !jobs.is_empty() {
                self.ensure_atlas_stage_size(offset)?;
                let stage = self.atlas_stage.as_ref().unwrap();
                for job in &jobs {
                    match job.target {
                        UploadTarget::Atlas(_) => stage.write_at(job.offset, &prepared.atlas_data),
                        UploadTarget::Retained(key) => {
                            if let Some(source) =
                                prepared.textures.iter().find(|source| source.key == key)
                            {
                                stage.write_at(job.offset, source.pixmap.data());
                            }
                        }
                    }
                }
            }
            self.ensure_vertex_buffer(&prepared.vertices)?;
            Ok(PassUploads {
                atlas_generation: generation,
                jobs,
            })
        }
    }

    fn render_prepared(
        &mut self,
        prepared: &PreparedScene,
        pixmap: &mut Pixmap,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        unsafe {
            let pass = self.prepare_pass(prepared)?;
            self.ensure_target(width, height)?;
            self.ensure_readback(width, height)?;
            let (framebuffer, image) = {
                let target = self
                    .targets
                    .get(&(width, height))
                    .ok_or_else(|| "missing target".to_string())?;
                (target.framebuffer, target.image)
            };
            self.record_and_submit(
                width,
                height,
                prepared,
                &pass,
                framebuffer,
                vk::Framebuffer::null(),
                image,
                true,
                None,
            )?;
            let readback = self.readback.as_ref().unwrap();
            let bytes = (width as usize)
                .saturating_mul(height as usize)
                .saturating_mul(4);
            let data = pixmap.data_mut();
            if data.len() < bytes || readback.capacity < bytes as u64 {
                return Err("readback buffer too small".to_string());
            }
            ptr::copy_nonoverlapping(readback.mapped, data.as_mut_ptr(), bytes);
        }
        Ok(())
    }

    pub fn render_scene_to_dmabuf(&mut self, scene: &Scene, key: u64) -> Result<(), String> {
        let Some((width, height)) = self
            .dmabuf_targets
            .get(&key)
            .map(|target| (target.width, target.height))
        else {
            return Err("missing dmabuf target".to_string());
        };
        self.prepare_and_run(scene, width, height, |this, prepared, width, height| {
            this.render_prepared_to_dmabuf(prepared, key, width, height)
        })
    }

    fn render_prepared_to_dmabuf(
        &mut self,
        prepared: &PreparedScene,
        key: u64,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        unsafe {
            let pass = self.prepare_pass(prepared)?;
            let (framebuffer, image) = {
                let target = self
                    .dmabuf_targets
                    .get(&key)
                    .ok_or_else(|| "missing dmabuf target".to_string())?;
                (target.framebuffer, target.image)
            };
            self.record_and_submit(
                width,
                height,
                prepared,
                &pass,
                framebuffer,
                vk::Framebuffer::null(),
                image,
                false,
                None,
            )
        }
    }

    pub fn render_scene_to_dmabuf_partial(
        &mut self,
        scene: &Scene,
        key: u64,
        rects: &[(i32, i32, u32, u32)],
    ) -> Result<(), String> {
        let Some((width, height)) = self
            .dmabuf_targets
            .get(&key)
            .map(|target| (target.width, target.height))
        else {
            return Err("missing dmabuf target".to_string());
        };
        if rects.is_empty() {
            return Ok(());
        }
        self.prepare_and_run(scene, width, height, |this, prepared, width, height| {
            this.render_prepared_to_dmabuf_partial(prepared, key, width, height, rects)
        })
    }

    fn render_prepared_to_dmabuf_partial(
        &mut self,
        prepared: &PreparedScene,
        key: u64,
        width: u32,
        height: u32,
        rects: &[(i32, i32, u32, u32)],
    ) -> Result<(), String> {
        unsafe {
            let pass = self.prepare_pass(prepared)?;
            let (framebuffer, partial_framebuffer, image) = {
                let target = self
                    .dmabuf_targets
                    .get(&key)
                    .ok_or_else(|| "missing dmabuf target".to_string())?;
                (target.framebuffer, target.partial_framebuffer, target.image)
            };
            self.record_and_submit(
                width,
                height,
                prepared,
                &pass,
                framebuffer,
                partial_framebuffer,
                image,
                false,
                Some(rects),
            )
        }
    }

    pub fn create_dmabuf_target(
        &mut self,
        width: u32,
        height: u32,
    ) -> Result<ExportTarget, String> {
        if !self.ctx.dmabuf_supported {
            return Err("dmabuf unsupported".to_string());
        }
        if width == 0 || height == 0 {
            return Err("zero target".to_string());
        }
        unsafe { self.create_dmabuf_target_inner(width, height) }
    }

    unsafe fn create_dmabuf_target_inner(
        &mut self,
        width: u32,
        height: u32,
    ) -> Result<ExportTarget, String> {
        unsafe {
            let modifiers = [DRM_FORMAT_MOD_LINEAR];
            let mut external = vk::ExternalMemoryImageCreateInfo::default()
                .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
            let mut list = vk::ImageDrmFormatModifierListCreateInfoEXT::default()
                .drm_format_modifiers(&modifiers);
            let info = vk::ImageCreateInfo::default()
                .image_type(vk::ImageType::TYPE_2D)
                .format(TARGET_FORMAT)
                .extent(vk::Extent3D {
                    width,
                    height,
                    depth: 1,
                })
                .mip_levels(1)
                .array_layers(1)
                .samples(vk::SampleCountFlags::TYPE_1)
                .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
                .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
                .sharing_mode(vk::SharingMode::EXCLUSIVE)
                .initial_layout(vk::ImageLayout::UNDEFINED)
                .push_next(&mut external)
                .push_next(&mut list);
            let image = self
                .ctx
                .device
                .create_image(&info, None)
                .map_err(|err| format!("create dmabuf image: {}", err))?;
            let cleanup_image = || {
                self.ctx.device.destroy_image(image, None);
            };
            let layout = self.ctx.device.get_image_subresource_layout(
                image,
                vk::ImageSubresource {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    array_layer: 0,
                },
            );
            let Ok(stride) = u32::try_from(layout.row_pitch) else {
                cleanup_image();
                return Err("dmabuf stride overflow".to_string());
            };
            let Ok(offset) = u32::try_from(layout.offset) else {
                cleanup_image();
                return Err("dmabuf offset overflow".to_string());
            };
            if let Some(drm) = self.ctx.drm_modifier.as_ref() {
                let mut props = vk::ImageDrmFormatModifierPropertiesEXT::default();
                if let Err(err) = drm.get_image_drm_format_modifier_properties(image, &mut props)
                {
                    cleanup_image();
                    return Err(format!("query dmabuf modifier: {}", err));
                }
                if props.drm_format_modifier != DRM_FORMAT_MOD_LINEAR {
                    cleanup_image();
                    return Err("dmabuf not linear".to_string());
                }
            }
            let requirements = self.ctx.device.get_image_memory_requirements(image);
            let Some(memory_type) = self.ctx.find_memory_type(
                requirements.memory_type_bits,
                vk::MemoryPropertyFlags::empty(),
                vk::MemoryPropertyFlags::DEVICE_LOCAL,
            ) else {
                cleanup_image();
                return Err("no dmabuf image memory type".to_string());
            };
            let mut export_alloc = vk::ExportMemoryAllocateInfo::default()
                .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
            let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
            let alloc = vk::MemoryAllocateInfo::default()
                .allocation_size(requirements.size)
                .memory_type_index(memory_type)
                .push_next(&mut export_alloc)
                .push_next(&mut dedicated);
            let memory = match self.ctx.device.allocate_memory(&alloc, None) {
                Ok(memory) => memory,
                Err(err) => {
                    cleanup_image();
                    return Err(format!("allocate dmabuf memory: {}", err));
                }
            };
            if let Err(err) = self.ctx.device.bind_image_memory(image, memory, 0) {
                self.ctx.device.free_memory(memory, None);
                cleanup_image();
                return Err(format!("bind dmabuf memory: {}", err));
            }
            let fd_info = vk::MemoryGetFdInfoKHR::default()
                .memory(memory)
                .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
            let raw_fd = match self
                .ctx
                .external_memory_fd
                .as_ref()
                .ok_or_else(|| "missing external_memory_fd".to_string())
                .and_then(|ext| {
                    ext.get_memory_fd(&fd_info)
                        .map_err(|err| format!("get dmabuf fd: {}", err))
                }) {
                Ok(fd) => fd,
                Err(err) => {
                    self.ctx.device.free_memory(memory, None);
                    cleanup_image();
                    return Err(err);
                }
            };
            let view = match self.ctx.create_image_view(image) {
                Ok(view) => view,
                Err(err) => {
                    self.ctx.device.free_memory(memory, None);
                    cleanup_image();
                    return Err(err);
                }
            };
            let fb_info = vk::FramebufferCreateInfo::default()
                .render_pass(self.render_pass)
                .attachments(slice::from_ref(&view))
                .width(width)
                .height(height)
                .layers(1);
            let framebuffer = match self.ctx.device.create_framebuffer(&fb_info, None) {
                Ok(framebuffer) => framebuffer,
                Err(err) => {
                    self.ctx.device.destroy_image_view(view, None);
                    self.ctx.device.free_memory(memory, None);
                    cleanup_image();
                    return Err(format!("create dmabuf framebuffer: {}", err));
                }
            };
            let partial_fb_info = vk::FramebufferCreateInfo::default()
                .render_pass(self.partial_render_pass)
                .attachments(slice::from_ref(&view))
                .width(width)
                .height(height)
                .layers(1);
            let partial_framebuffer = match self.ctx.device.create_framebuffer(&partial_fb_info, None) {
                Ok(framebuffer) => framebuffer,
                Err(err) => {
                    self.ctx.device.destroy_framebuffer(framebuffer, None);
                    self.ctx.device.destroy_image_view(view, None);
                    self.ctx.device.free_memory(memory, None);
                    cleanup_image();
                    return Err(format!("create partial dmabuf framebuffer: {}", err));
                }
            };
            let key = NEXT_DMABUF_ID.fetch_add(1, Ordering::Relaxed);
            self.dmabuf_targets.insert(
                key,
                DmabufTarget {
                    image,
                    memory,
                    view,
                    framebuffer,
                    partial_framebuffer,
                    width,
                    height,
                },
            );
            Ok(ExportTarget {
                key,
                format: DRM_FORMAT_ABGR8888,
                modifier: DRM_FORMAT_MOD_LINEAR,
                stride,
                offset,
                fd: OwnedFd::from_raw_fd(raw_fd),
            })
        }
    }

    pub fn destroy_dmabuf_target(&mut self, key: u64) {
        if let Some(target) = self.dmabuf_targets.remove(&key) {
            unsafe {
                let _ = self.ctx.device.device_wait_idle();
                self.destroy_dmabuf_target_resource(target);
            }
        }
    }

    fn update_descriptor(&self, set: vk::DescriptorSet, view: vk::ImageView) {
        let image_info = vk::DescriptorImageInfo {
            sampler: vk::Sampler::null(),
            image_view: view,
            image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        };
        let sampler_info = vk::DescriptorImageInfo {
            sampler: self.sampler,
            image_view: vk::ImageView::null(),
            image_layout: vk::ImageLayout::UNDEFINED,
        };
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(slice::from_ref(&image_info)),
            vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(1)
                .descriptor_type(vk::DescriptorType::SAMPLER)
                .image_info(slice::from_ref(&sampler_info)),
        ];
        unsafe {
            self.ctx
                .device
                .update_descriptor_sets(&writes, &[]);
        }
    }

    unsafe fn allocate_texture_descriptor(
        &self,
        view: vk::ImageView,
    ) -> Result<vk::DescriptorSet, String> {
        unsafe {
            let alloc_info = vk::DescriptorSetAllocateInfo::default()
                .descriptor_pool(self.descriptor_pool)
                .set_layouts(slice::from_ref(&self.descriptor_set_layout));
            let set = self
                .ctx
                .device
                .allocate_descriptor_sets(&alloc_info)
                .map_err(|err| format!("allocate descriptor set: {}", err))?
                .into_iter()
                .next()
                .ok_or_else(|| "no descriptor set".to_string())?;
            self.update_descriptor(set, view);
            Ok(set)
        }
    }

    unsafe fn destroy_atlas(&self, atlas: Atlas) {
        unsafe {
            let _ = self.ctx.device.free_descriptor_sets(
                self.descriptor_pool,
                slice::from_ref(&atlas.descriptor_set),
            );
            self.ctx.device.destroy_image_view(atlas.view, None);
            self.ctx.device.destroy_image(atlas.image, None);
            self.ctx.device.free_memory(atlas.memory, None);
        }
    }

    unsafe fn ensure_atlas(
        &mut self,
        generation: u64,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        if self.atlases.contains_key(&generation) {
            return Ok(());
        }
        if self.atlases.len() >= 8 {
            if let Some(old_key) = self.atlases.keys().next().copied() {
                if let Some(old) = self.atlases.remove(&old_key) {
                    unsafe {
                        self.destroy_atlas(old);
                    }
                }
            }
        }
        let (image, memory) = unsafe {
            self.ctx.create_image(
                width,
                height,
                vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
            )
        }?;
        let view = match unsafe { self.ctx.create_image_view(image) } {
            Ok(view) => view,
            Err(err) => {
                unsafe {
                    self.ctx.device.destroy_image(image, None);
                    self.ctx.device.free_memory(memory, None);
                }
                return Err(err);
            }
        };
        let descriptor_set = match unsafe { self.allocate_texture_descriptor(view) } {
            Ok(set) => set,
            Err(err) => {
                unsafe {
                    self.ctx.device.destroy_image_view(view, None);
                    self.ctx.device.destroy_image(image, None);
                    self.ctx.device.free_memory(memory, None);
                }
                return Err(err);
            }
        };
        self.atlases.insert(
            generation,
            Atlas {
                image,
                memory,
                view,
                descriptor_set,
                width,
                height,
                layout: vk::ImageLayout::UNDEFINED,
            },
        );
        Ok(())
    }

    unsafe fn ensure_retained(
        &mut self,
        key: TextureKey,
        width: u32,
        height: u32,
    ) -> Result<bool, String> {
        if let Some(existing) = self.retained.get(&key) {
            if existing.width == width && existing.height == height {
                return Ok(false);
            }
            if let Some(old) = self.retained.remove(&key) {
                unsafe {
                    self.destroy_atlas(old);
                }
            }
        }
        let (image, memory) = unsafe {
            self.ctx.create_image(
                width,
                height,
                vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
            )
        }?;
        let view = match unsafe { self.ctx.create_image_view(image) } {
            Ok(view) => view,
            Err(err) => {
                unsafe {
                    self.ctx.device.destroy_image(image, None);
                    self.ctx.device.free_memory(memory, None);
                }
                return Err(err);
            }
        };
        let descriptor_set = match unsafe { self.allocate_texture_descriptor(view) } {
            Ok(set) => set,
            Err(err) => {
                unsafe {
                    self.ctx.device.destroy_image_view(view, None);
                    self.ctx.device.destroy_image(image, None);
                    self.ctx.device.free_memory(memory, None);
                }
                return Err(err);
            }
        };
        self.retained.insert(
            key,
            Atlas {
                image,
                memory,
                view,
                descriptor_set,
                width,
                height,
                layout: vk::ImageLayout::UNDEFINED,
            },
        );
        Ok(true)
    }

    unsafe fn ensure_atlas_stage_size(&mut self, size: u64) -> Result<(), String> {
        let needed = size.max(4);
        let needs_new = self
            .atlas_stage
            .as_ref()
            .is_none_or(|buffer| buffer.capacity < needed);
        if needs_new {
            let old = self.atlas_stage.take();
            unsafe { destroy_host_buffer(&self.ctx, old) };
            let buffer = unsafe {
                create_host_buffer(
                    &self.ctx,
                    needed,
                    vk::BufferUsageFlags::TRANSFER_SRC,
                    vk::MemoryPropertyFlags::HOST_CACHED,
                )
            }?;
            self.atlas_stage = Some(buffer);
        }
        Ok(())
    }

    unsafe fn ensure_vertex_buffer(&mut self, vertices: &[Vertex]) -> Result<(), String> {
        let bytes = vertex_bytes(vertices);
        let needed = (bytes.len() as u64).max(4);
        let needs_new = self
            .vertex_buffer
            .as_ref()
            .is_none_or(|buffer| buffer.capacity < needed);
        if needs_new {
            let old = self.vertex_buffer.take();
            unsafe { destroy_host_buffer(&self.ctx, old) };
            let buffer = unsafe {
                create_host_buffer(
                    &self.ctx,
                    needed,
                    vk::BufferUsageFlags::VERTEX_BUFFER,
                    vk::MemoryPropertyFlags::HOST_CACHED,
                )
            }?;
            self.vertex_buffer = Some(buffer);
        }
        self.vertex_buffer.as_ref().unwrap().write(bytes);
        Ok(())
    }

    unsafe fn ensure_target(&mut self, width: u32, height: u32) -> Result<(), String> {
        let key = (width, height);
        if self.targets.contains_key(&key) {
            return Ok(());
        }
        if self.targets.len() >= 6 {
            if let Some(old_key) = self.targets.keys().next().copied() {
                if let Some(target) = self.targets.remove(&old_key) {
                    unsafe { self.destroy_target(target) };
                }
            }
        }
        let (image, memory) = unsafe {
            self.ctx.create_image(
                width,
                height,
                vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC,
            )
        }?;
        let view = match unsafe { self.ctx.create_image_view(image) } {
            Ok(view) => view,
            Err(err) => {
                unsafe {
                    self.ctx.device.destroy_image(image, None);
                    self.ctx.device.free_memory(memory, None);
                }
                return Err(err);
            }
        };
        let fb_info = vk::FramebufferCreateInfo::default()
            .render_pass(self.render_pass)
            .attachments(slice::from_ref(&view))
            .width(width)
            .height(height)
            .layers(1);
        let framebuffer = match unsafe { self.ctx.device.create_framebuffer(&fb_info, None) } {
            Ok(framebuffer) => framebuffer,
            Err(err) => {
                unsafe {
                    self.ctx.device.destroy_image_view(view, None);
                    self.ctx.device.destroy_image(image, None);
                    self.ctx.device.free_memory(memory, None);
                }
                return Err(format!("create framebuffer: {}", err));
            }
        };
        self.targets.insert(
            key,
            Target {
                image,
                memory,
                view,
                framebuffer,
            },
        );
        Ok(())
    }

    unsafe fn ensure_readback(&mut self, width: u32, height: u32) -> Result<(), String> {
        let needed = (width as u64)
            .saturating_mul(height as u64)
            .saturating_mul(4);
        let needs_new = self
            .readback
            .as_ref()
            .is_none_or(|buffer| buffer.capacity < needed);
        if needs_new {
            let old = self.readback.take();
            unsafe { destroy_host_buffer(&self.ctx, old) };
            let buffer = unsafe {
                create_host_buffer(
                    &self.ctx,
                    needed,
                    vk::BufferUsageFlags::TRANSFER_DST,
                    vk::MemoryPropertyFlags::HOST_CACHED,
                )
            }?;
            self.readback = Some(buffer);
        }
        Ok(())
    }

    unsafe fn destroy_target(&self, target: Target) {
        unsafe {
            self.ctx.device.destroy_framebuffer(target.framebuffer, None);
            self.ctx.device.destroy_image_view(target.view, None);
            self.ctx.device.destroy_image(target.image, None);
            self.ctx.device.free_memory(target.memory, None);
        }
    }

    unsafe fn destroy_dmabuf_target_resource(&self, target: DmabufTarget) {
        unsafe {
            self.ctx.device.destroy_framebuffer(target.partial_framebuffer, None);
            self.ctx.device.destroy_framebuffer(target.framebuffer, None);
            self.ctx.device.destroy_image_view(target.view, None);
            self.ctx.device.destroy_image(target.image, None);
            self.ctx.device.free_memory(target.memory, None);
        }
    }

    unsafe fn transition(
        &self,
        command_buffer: vk::CommandBuffer,
        image: vk::Image,
        old_layout: vk::ImageLayout,
        new_layout: vk::ImageLayout,
        src_stage: vk::PipelineStageFlags,
        dst_stage: vk::PipelineStageFlags,
        src_access: vk::AccessFlags,
        dst_access: vk::AccessFlags,
    ) {
        let range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .base_mip_level(0)
            .level_count(1)
            .base_array_layer(0)
            .layer_count(1);
        let barrier = vk::ImageMemoryBarrier::default()
            .src_access_mask(src_access)
            .dst_access_mask(dst_access)
            .old_layout(old_layout)
            .new_layout(new_layout)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(range);
        unsafe {
            self.ctx.device.cmd_pipeline_barrier(
                command_buffer,
                src_stage,
                dst_stage,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                slice::from_ref(&barrier),
            );
        }
    }

    unsafe fn record_and_submit(
        &mut self,
        width: u32,
        height: u32,
        prepared: &PreparedScene,
        uploads: &PassUploads,
        framebuffer: vk::Framebuffer,
        partial_framebuffer: vk::Framebuffer,
        target_image: vk::Image,
        readback: bool,
        partial_rects: Option<&[(i32, i32, u32, u32)]>,
    ) -> Result<(), String> {
        let generation = uploads.atlas_generation;
        let readback_buffer = self
            .readback
            .as_ref()
            .map(|buffer| buffer.buffer)
            .unwrap_or(vk::Buffer::null());
        let stage_buffer = self
            .atlas_stage
            .as_ref()
            .map(|buffer| buffer.buffer);
        let vertex_buffer = self.vertex_buffer.as_ref().unwrap().buffer;
        let command_buffer = self.command_buffer;
        unsafe {
            self.ctx
                .device
                .reset_command_pool(self.command_pool, vk::CommandPoolResetFlags::empty())
                .map_err(|err| format!("reset command pool: {}", err))?;
            let begin = vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            self.ctx
                .device
                .begin_command_buffer(command_buffer, &begin)
                .map_err(|err| format!("begin command buffer: {}", err))?;
            for job in &uploads.jobs {
                let (image, old_layout) = match job.target {
                    UploadTarget::Atlas(generation) => {
                        let atlas = self
                            .atlases
                            .get(&generation)
                            .ok_or_else(|| "missing atlas".to_string())?;
                        (atlas.image, atlas.layout)
                    }
                    UploadTarget::Retained(key) => {
                        let texture = self
                            .retained
                            .get(&key)
                            .ok_or_else(|| "missing texture".to_string())?;
                        (texture.image, texture.layout)
                    }
                };
                if old_layout == vk::ImageLayout::UNDEFINED {
                    self.transition(
                        command_buffer,
                        image,
                        vk::ImageLayout::UNDEFINED,
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                        vk::PipelineStageFlags::TOP_OF_PIPE,
                        vk::PipelineStageFlags::TRANSFER,
                        vk::AccessFlags::empty(),
                        vk::AccessFlags::TRANSFER_WRITE,
                    );
                } else {
                    self.transition(
                        command_buffer,
                        image,
                        old_layout,
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                        vk::PipelineStageFlags::FRAGMENT_SHADER,
                        vk::PipelineStageFlags::TRANSFER,
                        vk::AccessFlags::SHADER_READ,
                        vk::AccessFlags::TRANSFER_WRITE,
                    );
                }
                let copy = vk::BufferImageCopy {
                    buffer_offset: job.offset,
                    buffer_row_length: 0,
                    buffer_image_height: 0,
                    image_subresource: vk::ImageSubresourceLayers {
                        aspect_mask: vk::ImageAspectFlags::COLOR,
                        mip_level: 0,
                        base_array_layer: 0,
                        layer_count: 1,
                    },
                    image_offset: vk::Offset3D { x: 0, y: 0, z: 0 },
                    image_extent: vk::Extent3D {
                        width: job.width,
                        height: job.height,
                        depth: 1,
                    },
                };
                self.ctx.device.cmd_copy_buffer_to_image(
                    command_buffer,
                    stage_buffer.unwrap(),
                    image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    slice::from_ref(&copy),
                );
                self.transition(
                    command_buffer,
                    image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::FRAGMENT_SHADER,
                    vk::AccessFlags::TRANSFER_WRITE,
                    vk::AccessFlags::SHADER_READ,
                );
            }
            let is_partial = partial_rects.is_some();
            if is_partial {
                self.transition(
                    command_buffer,
                    target_image,
                    vk::ImageLayout::GENERAL,
                    vk::ImageLayout::GENERAL,
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                    vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                    vk::AccessFlags::COLOR_ATTACHMENT_READ
                        | vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                );
            }
            let render_pass = if is_partial {
                self.partial_render_pass
            } else {
                self.render_pass
            };
            let active_framebuffer = if is_partial {
                partial_framebuffer
            } else {
                framebuffer
            };
            let pipeline = if is_partial {
                self.partial_pipeline
            } else {
                self.pipeline
            };
            let clear_values = [vk::ClearValue {
                color: vk::ClearColorValue {
                    float32: [0.0, 0.0, 0.0, 0.0],
                },
            }];
            let render_area = vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: vk::Extent2D { width, height },
            };
            let render_begin = vk::RenderPassBeginInfo::default()
                .render_pass(render_pass)
                .framebuffer(active_framebuffer)
                .render_area(render_area)
                .clear_values(&clear_values);
            self.ctx.device.cmd_begin_render_pass(
                command_buffer,
                &render_begin,
                vk::SubpassContents::INLINE,
            );
            let viewport = vk::Viewport {
                x: 0.0,
                y: 0.0,
                width: width as f32,
                height: height as f32,
                min_depth: 0.0,
                max_depth: 1.0,
            };
            self.ctx
                .device
                .cmd_set_viewport(command_buffer, 0, slice::from_ref(&viewport));
            let partial_scissors = partial_rects.map(|rects| {
                let mut scissors = Vec::new();
                for &(x, y, rect_w, rect_h) in rects {
                    let x0 = x.max(0) as u32;
                    let y0 = y.max(0) as u32;
                    let x1 = (x.saturating_add(rect_w as i32)).max(0) as u32;
                    let y1 = (y.saturating_add(rect_h as i32)).max(0) as u32;
                    let x1 = x1.min(width);
                    let y1 = y1.min(height);
                    if x1 <= x0 || y1 <= y0 {
                        continue;
                    }
                    scissors.push(vk::Rect2D {
                        offset: vk::Offset2D {
                            x: x0 as i32,
                            y: y0 as i32,
                        },
                        extent: vk::Extent2D {
                            width: x1 - x0,
                            height: y1 - y0,
                        },
                    });
                }
                scissors
            });
            if let Some(scissors) = partial_scissors.as_ref() {
                if !scissors.is_empty() {
                    let clear = [vk::ClearAttachment {
                        aspect_mask: vk::ImageAspectFlags::COLOR,
                        color_attachment: 0,
                        clear_value: vk::ClearValue {
                            color: vk::ClearColorValue {
                                float32: [0.0, 0.0, 0.0, 0.0],
                            },
                        },
                    }];
                    let clear_rects: Vec<vk::ClearRect> = scissors
                        .iter()
                        .map(|rect| vk::ClearRect {
                            rect: *rect,
                            base_array_layer: 0,
                            layer_count: 1,
                        })
                        .collect();
                    self.ctx.device.cmd_clear_attachments(
                        command_buffer,
                        &clear,
                        &clear_rects,
                    );
                }
            }
            if !prepared.draws.is_empty() {
                self.ctx.device.cmd_bind_pipeline(
                    command_buffer,
                    vk::PipelineBindPoint::GRAPHICS,
                    pipeline,
                );
                self.ctx.device.cmd_bind_vertex_buffers(
                    command_buffer,
                    0,
                    slice::from_ref(&vertex_buffer),
                    &[0],
                );
                let draw_scissor = |scissor: vk::Rect2D| -> Result<(), String> {
                    self.ctx.device.cmd_set_scissor(
                        command_buffer,
                        0,
                        slice::from_ref(&scissor),
                    );
                    for draw in &prepared.draws {
                        let set = match draw.texture {
                            DrawTexture::Atlas => self
                                .atlases
                                .get(&generation)
                                .ok_or_else(|| "missing atlas".to_string())?
                                .descriptor_set,
                            DrawTexture::Texture(key) => self
                                .retained
                                .get(&key)
                                .ok_or_else(|| "missing texture".to_string())?
                                .descriptor_set,
                        };
                        self.ctx.device.cmd_bind_descriptor_sets(
                            command_buffer,
                            vk::PipelineBindPoint::GRAPHICS,
                            self.pipeline_layout,
                            0,
                            slice::from_ref(&set),
                            &[],
                        );
                        self.ctx.device.cmd_draw(
                            command_buffer,
                            draw.count,
                            1,
                            draw.first,
                            0,
                        );
                    }
                    Ok(())
                };
                if let Some(scissors) = partial_scissors.as_ref() {
                    for scissor in scissors {
                        draw_scissor(*scissor)?;
                    }
                } else {
                    let scissor = vk::Rect2D {
                        offset: vk::Offset2D { x: 0, y: 0 },
                        extent: vk::Extent2D { width, height },
                    };
                    draw_scissor(scissor)?;
                }
            }
            self.ctx.device.cmd_end_render_pass(command_buffer);
            if readback {
                self.transition(
                    command_buffer,
                    target_image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                    vk::AccessFlags::TRANSFER_READ,
                );
                let target_copy = vk::BufferImageCopy {
                    buffer_offset: 0,
                    buffer_row_length: 0,
                    buffer_image_height: 0,
                    image_subresource: vk::ImageSubresourceLayers {
                        aspect_mask: vk::ImageAspectFlags::COLOR,
                        mip_level: 0,
                        base_array_layer: 0,
                        layer_count: 1,
                    },
                    image_offset: vk::Offset3D { x: 0, y: 0, z: 0 },
                    image_extent: vk::Extent3D {
                        width,
                        height,
                        depth: 1,
                    },
                };
                self.ctx.device.cmd_copy_image_to_buffer(
                    command_buffer,
                    target_image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    readback_buffer,
                    slice::from_ref(&target_copy),
                );
            } else if !is_partial {
                self.transition(
                    command_buffer,
                    target_image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    vk::ImageLayout::GENERAL,
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                    vk::PipelineStageFlags::ALL_COMMANDS,
                    vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                    vk::AccessFlags::empty(),
                );
            }
            self.ctx
                .device
                .end_command_buffer(command_buffer)
                .map_err(|err| format!("end command buffer: {}", err))?;
            let submit = vk::SubmitInfo::default().command_buffers(slice::from_ref(&command_buffer));
            self.ctx
                .device
                .queue_submit(self.ctx.queue, slice::from_ref(&submit), self.fence)
                .map_err(|err| format!("queue submit: {}", err))?;
            self.ctx
                .device
                .wait_for_fences(slice::from_ref(&self.fence), true, u64::MAX)
                .map_err(|err| format!("queue wait: {}", err))?;
            self.ctx
                .device
                .reset_fences(slice::from_ref(&self.fence))
                .map_err(|err| format!("reset fence: {}", err))?;
        }
        for job in &uploads.jobs {
            match job.target {
                UploadTarget::Atlas(generation) => {
                    if let Some(atlas) = self.atlases.get_mut(&generation) {
                        atlas.layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
                    }
                }
                UploadTarget::Retained(key) => {
                    if let Some(texture) = self.retained.get_mut(&key) {
                        texture.layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
                    }
                }
            }
        }
        Ok(())
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        unsafe {
            let _ = self.ctx.device.device_wait_idle();
            for (_, target) in std::mem::take(&mut self.targets) {
                self.destroy_target(target);
            }
            for (_, target) in std::mem::take(&mut self.dmabuf_targets) {
                self.destroy_dmabuf_target_resource(target);
            }
            for (_, atlas) in std::mem::take(&mut self.atlases) {
                self.destroy_atlas(atlas);
            }
            for (_, texture) in std::mem::take(&mut self.retained) {
                self.destroy_atlas(texture);
            }
            if let Some(buffer) = self.vertex_buffer.take() {
                destroy_host_buffer(&self.ctx, Some(buffer));
            }
            if let Some(buffer) = self.atlas_stage.take() {
                destroy_host_buffer(&self.ctx, Some(buffer));
            }
            if let Some(buffer) = self.readback.take() {
                destroy_host_buffer(&self.ctx, Some(buffer));
            }
            self.ctx.device.destroy_fence(self.fence, None);
            self.ctx.device.destroy_sampler(self.sampler, None);
            self.ctx.device.destroy_pipeline(self.pipeline, None);
            self.ctx.device.destroy_pipeline(self.partial_pipeline, None);
            self.ctx.device.destroy_pipeline_layout(self.pipeline_layout, None);
            self.ctx.device.destroy_render_pass(self.render_pass, None);
            self.ctx.device.destroy_render_pass(self.partial_render_pass, None);
            self.ctx.device.destroy_descriptor_pool(self.descriptor_pool, None);
            self.ctx
                .device
                .destroy_descriptor_set_layout(self.descriptor_set_layout, None);
            self.ctx.device.destroy_command_pool(self.command_pool, None);
        }
    }
}
