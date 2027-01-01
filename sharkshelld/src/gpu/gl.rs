use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr;
use std::thread::ThreadId;

use glow::HasContext;
use khronos_egl as egl;
use tiny_skia::Pixmap;

use super::prepare::{vertex_bytes, DrawTexture, PreparedScene, Vertex};
use super::scene::{Scene, TextureKey};

const MAX_RETAINED: usize = 48;

const VERTEX_STRIDE: i32 = std::mem::size_of::<Vertex>() as i32;

pub struct Renderer {
    egl: egl::DynamicInstance<egl::EGL1_5>,
    display: egl::Display,
    context: egl::Context,
    surface: egl::Surface,
    gl: glow::Context,
    program: glow::Program,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    atlases: HashMap<u64, glow::Texture>,
    retained: HashMap<TextureKey, glow::Texture>,
    targets: HashMap<(u32, u32), glow::Texture>,
    fbo: glow::Framebuffer,
    uniform: Option<glow::UniformLocation>,
    device_name: String,
    max_tex: u32,
    prepared: HashMap<ThreadId, PreparedScene>,
}

impl Renderer {
    pub fn new(allow_software: bool) -> Result<Self, String> {
        let egl = unsafe { egl::DynamicInstance::<egl::EGL1_5>::load_required() }
            .map_err(|err| format!("load libEGL: {}", err))?;
        let display = unsafe {
            egl.get_platform_display(0x31DD, ptr::null_mut(), &[egl::ATTRIB_NONE])
                .or_else(|_| {
                    egl.get_display(egl::DEFAULT_DISPLAY)
                        .ok_or(egl::Error::NotInitialized)
                })
        }
        .map_err(|err| format!("egl display: {}", err))?;
        egl.initialize(display)
            .map_err(|err| format!("egl initialize: {}", err))?;
        egl.bind_api(egl::OPENGL_API)
            .map_err(|err| format!("egl bind api: {}", err))?;
        let config_attribs = [
            egl::SURFACE_TYPE,
            egl::PBUFFER_BIT,
            egl::RENDERABLE_TYPE,
            egl::OPENGL_BIT,
            egl::RED_SIZE,
            8,
            egl::GREEN_SIZE,
            8,
            egl::BLUE_SIZE,
            8,
            egl::ALPHA_SIZE,
            8,
            egl::NONE,
        ];
        let config = egl
            .choose_first_config(display, &config_attribs)
            .map_err(|err| format!("egl config: {}", err))?
            .ok_or_else(|| "no egl config".to_string())?;
        let context_attribs = [
            egl::CONTEXT_MAJOR_VERSION,
            3,
            egl::CONTEXT_MINOR_VERSION,
            3,
            egl::CONTEXT_OPENGL_PROFILE_MASK,
            egl::CONTEXT_OPENGL_CORE_PROFILE_BIT,
            egl::NONE,
        ];
        let context = egl
            .create_context(display, config, None, &context_attribs)
            .map_err(|err| format!("egl context: {}", err))?;
        let surface_attribs = [egl::WIDTH, 1, egl::HEIGHT, 1, egl::NONE];
        let surface = egl
            .create_pbuffer_surface(display, config, &surface_attribs)
            .map_err(|err| format!("egl pbuffer: {}", err))?;
        egl.make_current(display, Some(surface), Some(surface), Some(context))
            .map_err(|err| format!("egl make current: {}", err))?;
        let gl = unsafe {
            glow::Context::from_loader_function(|name| {
                egl.get_proc_address(name)
                    .map_or(ptr::null(), |proc| proc as *const c_void)
            })
        };
        let device_name = unsafe { gl.get_parameter_string(glow::RENDERER) };
        let software = is_software_name(&device_name);
        if software && !allow_software {
            let _ = egl.make_current(display, None, None, None);
            let _ = egl.destroy_surface(display, surface);
            let _ = egl.destroy_context(display, context);
            let _ = egl.terminate(display);
            return Err(format!("software renderer rejected: {}", device_name));
        }
        let max_tex = unsafe {
            let value = gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE);
            if value > 0 {
                value as u32
            } else {
                2048
            }
        };
        let program = unsafe { create_program(&gl) }.inspect_err(|_| {
            let _ = egl.make_current(display, None, None, None);
            let _ = egl.destroy_surface(display, surface);
            let _ = egl.destroy_context(display, context);
            let _ = egl.terminate(display);
        })?;
        let uniform = unsafe {
            gl.get_uniform_location(program, "_group_0_binding_0_fs")
                .or_else(|| gl.get_uniform_location(program, "atlas_tex"))
        };
        let vao = unsafe { gl.create_vertex_array().map_err(|err| format!("vao: {}", err))? };
        let vbo = unsafe { gl.create_buffer().map_err(|err| format!("vbo: {}", err))? };
        let fbo =
            unsafe { gl.create_framebuffer().map_err(|err| format!("framebuffer: {}", err))? };
        unsafe {
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            let sizes = [2i32, 2, 4, 4, 4, 4, 4, 4, 4, 4, 4];
            let mut offset = 0i32;
            for (index, size) in sizes.into_iter().enumerate() {
                gl.enable_vertex_attrib_array(index as u32);
                gl.vertex_attrib_pointer_f32(
                    index as u32,
                    size,
                    glow::FLOAT,
                    false,
                    VERTEX_STRIDE,
                    offset,
                );
                offset += size * 4;
            }
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::SCISSOR_TEST);
            gl.enable(glow::BLEND);
            gl.blend_func_separate(
                glow::ONE,
                glow::ONE_MINUS_SRC_ALPHA,
                glow::ONE,
                glow::ONE_MINUS_SRC_ALPHA,
            );
            gl.color_mask(true, true, true, true);
        }
        let _ = egl.make_current(display, None, None, None);
        Ok(Renderer {
            egl,
            display,
            context,
            surface,
            gl,
            program,
            vao,
            vbo,
            atlases: HashMap::new(),
            retained: HashMap::new(),
            targets: HashMap::new(),
            fbo,
            uniform,
            device_name,
            max_tex,
            prepared: HashMap::new(),
        })
    }

    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    pub fn trim(&mut self) {
        self.prepared.clear();
        if self
            .egl
            .make_current(
                self.display,
                Some(self.surface),
                Some(self.surface),
                Some(self.context),
            )
            .is_ok()
        {
            unsafe {
                for (_, atlas) in self.atlases.drain() {
                    self.gl.delete_texture(atlas);
                }
                for (_, texture) in self.retained.drain() {
                    self.gl.delete_texture(texture);
                }
            }
            let _ = self.egl.make_current(self.display, None, None, None);
        } else {
            self.atlases.clear();
            self.retained.clear();
        }
    }

    pub fn render(&mut self, scene: &Scene, pixmap: &mut Pixmap) -> Result<(), String> {
        self.egl
            .make_current(
                self.display,
                Some(self.surface),
                Some(self.surface),
                Some(self.context),
            )
            .map_err(|err| format!("egl make current: {}", err))?;
        let result = self.render_current(scene, pixmap);
        let _ = self.egl.make_current(self.display, None, None, None);
        result
    }

    fn render_current(&mut self, scene: &Scene, pixmap: &mut Pixmap) -> Result<(), String> {
        let width = pixmap.width();
        let height = pixmap.height();
        if width == 0 || height == 0 {
            return Err("zero target".to_string());
        }
        let key = std::thread::current().id();
        let mut prepared = self.prepared.remove(&key).unwrap_or_default();
        let previous_generation = prepared.atlas_generation;
        if let Err(err) = prepared.prepare(scene, pixmap, self.max_tex, MAX_RETAINED) {
            self.prepared.insert(key, prepared);
            return Err(err);
        }
        if prepared.atlas_generation != previous_generation {
            if let Some(old) = self.atlases.remove(&previous_generation) {
                unsafe {
                    self.gl.delete_texture(old);
                }
            }
        }
        let result = self.render_prepared(&prepared, pixmap, width, height);
        prepared.textures.clear();
        self.prepared.insert(key, prepared);
        result
    }

    fn render_prepared(
        &mut self,
        prepared: &PreparedScene,
        pixmap: &mut Pixmap,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        unsafe {
            let target = self.ensure_target(width, height)?;
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            self.gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(target),
                0,
            );
            self.gl.viewport(0, 0, width as i32, height as i32);
            self.gl.clear_color(0.0, 0.0, 0.0, 0.0);
            self.gl.clear(glow::COLOR_BUFFER_BIT);
            if !prepared.vertices.is_empty() {
                let atlas = self.ensure_atlas(prepared)?;
                self.ensure_retained_textures(prepared)?;
                self.gl.use_program(Some(self.program));
                if let Some(uniform) = self.uniform.as_ref() {
                    self.gl.uniform_1_i32(Some(uniform), 0);
                }
                self.gl.bind_vertex_array(Some(self.vao));
                self.gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
                self.gl.buffer_data_u8_slice(
                    glow::ARRAY_BUFFER,
                    vertex_bytes(&prepared.vertices),
                    glow::DYNAMIC_DRAW,
                );
                self.gl.active_texture(glow::TEXTURE0);
                for draw in &prepared.draws {
                    let texture = match draw.texture {
                        DrawTexture::Atlas => atlas,
                        DrawTexture::Texture(key) => {
                            *self.retained.get(&key).ok_or_else(|| "missing texture".to_string())?
                        }
                    };
                    self.gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                    self.gl
                        .draw_arrays(glow::TRIANGLES, draw.first as i32, draw.count as i32);
                }
            }
            self.gl.read_pixels(
                0,
                0,
                width as i32,
                height as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(pixmap.data_mut())),
            );
            self.gl.bind_vertex_array(None);
            self.gl.bind_texture(glow::TEXTURE_2D, None);
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
        Ok(())
    }

    unsafe fn ensure_atlas(&mut self, prepared: &PreparedScene) -> Result<glow::Texture, String> {
        let generation = prepared.atlas_generation;
        if let Some(texture) = self.atlases.get(&generation).copied() {
            return Ok(texture);
        }
        if self.atlases.len() >= 8 {
            if let Some(old_key) = self.atlases.keys().next().copied() {
                if let Some(old) = self.atlases.remove(&old_key) {
                    unsafe {
                        self.gl.delete_texture(old);
                    }
                }
            }
        }
        let texture = unsafe { self.gl.create_texture().map_err(|err| format!("texture: {}", err))? };
        unsafe {
            self.gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            self.gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                prepared.atlas_w as i32,
                prepared.atlas_h as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&prepared.atlas_data)),
            );
            self.gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            self.gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            self.gl.bind_texture(glow::TEXTURE_2D, None);
        }
        self.atlases.insert(generation, texture);
        Ok(texture)
    }

    unsafe fn ensure_retained_textures(&mut self, prepared: &PreparedScene) -> Result<(), String> {
        unsafe {
        let used: Vec<TextureKey> = prepared.textures.iter().map(|source| source.key).collect();
        let stale: Vec<TextureKey> = self
            .retained
            .keys()
            .copied()
            .filter(|key| used.iter().any(|used| used.id == key.id && used != key))
            .collect();
        for key in stale {
            if let Some(old) = self.retained.remove(&key) {
                self.gl.delete_texture(old);
            }
        }
        let missing = prepared
            .textures
            .iter()
            .filter(|source| !self.retained.contains_key(&source.key))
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
                    self.gl.delete_texture(old);
                }
            }
        }
        for source in &prepared.textures {
            if self.retained.contains_key(&source.key) {
                continue;
            }
            let texture = self
                .gl
                .create_texture()
                .map_err(|err| format!("texture: {}", err))?;
            self.gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            self.gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                source.pixmap.width() as i32,
                source.pixmap.height() as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(source.pixmap.data())),
            );
            self.gl
                .tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            self.gl
                .tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            self.gl.bind_texture(glow::TEXTURE_2D, None);
            self.retained.insert(source.key, texture);
        }
        Ok(())
        }
    }

    unsafe fn ensure_target(&mut self, width: u32, height: u32) -> Result<glow::Texture, String> {
        let key = (width, height);
        if let Some(target) = self.targets.get(&key).copied() {
            return Ok(target);
        }
        if self.targets.len() >= 6 {
            if let Some(old_key) = self.targets.keys().next().copied() {
                if let Some(old) = self.targets.remove(&old_key) {
                    unsafe {
                        self.gl.delete_texture(old);
                    }
                }
            }
        }
        let target = unsafe { self.gl.create_texture().map_err(|err| format!("texture: {}", err))? };
        unsafe {
            self.gl.bind_texture(glow::TEXTURE_2D, Some(target));
            self.gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                width as i32,
                height as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            self.gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
            self.gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
            self.gl.bind_texture(glow::TEXTURE_2D, None);
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            self.gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(target),
                0,
            );
            let status = self.gl.check_framebuffer_status(glow::FRAMEBUFFER);
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            if status != glow::FRAMEBUFFER_COMPLETE {
                self.gl.delete_texture(target);
                return Err(format!("framebuffer incomplete: {:#x}", status));
            }
        }
        self.targets.insert(key, target);
        Ok(target)
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        unsafe {
            let _ = self.egl.make_current(
                self.display,
                Some(self.surface),
                Some(self.surface),
                Some(self.context),
            );
            for (_, target) in self.targets.drain() {
                self.gl.delete_texture(target);
            }
            for (_, atlas) in self.atlases.drain() {
                self.gl.delete_texture(atlas);
            }
            for (_, texture) in self.retained.drain() {
                self.gl.delete_texture(texture);
            }
            self.gl.delete_framebuffer(self.fbo);
            self.gl.delete_buffer(self.vbo);
            self.gl.delete_vertex_array(self.vao);
            self.gl.delete_program(self.program);
            let _ = self.egl.make_current(self.display, None, None, None);
            let _ = self.egl.destroy_surface(self.display, self.surface);
            let _ = self.egl.destroy_context(self.display, self.context);
            let _ = self.egl.terminate(self.display);
        }
    }
}

unsafe impl Send for Renderer {}

unsafe fn compile_shader(gl: &glow::Context, kind: u32, source: &str) -> Result<glow::Shader, String> {
    let shader = unsafe { gl.create_shader(kind).map_err(|err| format!("shader: {}", err))? };
    unsafe {
        gl.shader_source(shader, source);
        gl.compile_shader(shader);
        if !gl.get_shader_compile_status(shader) {
            let log = gl.get_shader_info_log(shader);
            gl.delete_shader(shader);
            return Err(format!("shader compile failed: {}", log));
        }
    }
    Ok(shader)
}

unsafe fn create_program(gl: &glow::Context) -> Result<glow::Program, String> {
    let vertex_source = include_str!(concat!(env!("OUT_DIR"), "/shader.vert.glsl"));
    let fragment_source = include_str!(concat!(env!("OUT_DIR"), "/shader.frag.glsl"));
    let vertex = unsafe { compile_shader(gl, glow::VERTEX_SHADER, vertex_source)? };
    let fragment = match unsafe { compile_shader(gl, glow::FRAGMENT_SHADER, fragment_source) } {
        Ok(shader) => shader,
        Err(err) => {
            unsafe {
                gl.delete_shader(vertex);
            }
            return Err(err);
        }
    };
    let program = unsafe { gl.create_program().map_err(|err| format!("program: {}", err))? };
    unsafe {
        gl.attach_shader(program, vertex);
        gl.attach_shader(program, fragment);
        gl.link_program(program);
        let linked = gl.get_program_link_status(program);
        let log = if linked {
            String::new()
        } else {
            gl.get_program_info_log(program)
        };
        gl.detach_shader(program, vertex);
        gl.detach_shader(program, fragment);
        gl.delete_shader(vertex);
        gl.delete_shader(fragment);
        if !linked {
            gl.delete_program(program);
            return Err(format!("program link failed: {}", log));
        }
    }
    Ok(program)
}

fn is_software_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("llvmpipe")
        || lower.contains("softpipe")
        || lower.contains("swrast")
        || lower.contains("swiftshader")
        || lower.contains("software")
        || lower.contains("basic render driver")
}
