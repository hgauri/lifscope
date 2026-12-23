//! Pictures on the graphics card. Pixels are uploaded once as the detector recorded them; the display range and the colours are
//! applied by the shader, so changing them moves no data.
use crate::data::{Plane, Volume};
use crate::lif::Pixel;
use eframe::egui::PaintCallbackInfo;
use eframe::glow::{self, HasContext, PixelUnpackData};
use std::collections::HashMap;
use std::sync::Arc;

type Gl = glow::Context;

const QUAD_VERT: &str = "#version 330 core
uniform vec4 dst;
uniform vec4 src;
out vec2 uv;
void main() {
    vec2 c = vec2(gl_VertexID & 1, gl_VertexID >> 1);
    vec2 p = mix(dst.xy, dst.zw, c);
    uv = mix(src.xy, src.zw, c);
    gl_Position = vec4(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
}";
const QUAD_FRAG: &str = "#version 330 core
uniform sampler2DArray pic;
uniform sampler2D lut;
uniform float layer;
uniform vec2 range;
uniform int rgb;
in vec2 uv;
out vec4 frag;
void main() {
    vec4 v = texture(pic, vec3(uv, layer));
    if (rgb == 1) { frag = vec4(v.rgb, 1.0); return; }
    float t = clamp((v.r - range.x) / max(range.y - range.x, 1e-9), 0.0, 1.0);
    frag = vec4(texture(lut, vec2((t * 255.0 + 0.5) / 256.0, 0.5)).rgb, 1.0);
}";
const FULL_VERT: &str = "#version 330 core
void main() { gl_Position = vec4(vec2(gl_VertexID & 1, gl_VertexID >> 1) * 4.0 - 1.0, 0.0, 1.0); }";

#[derive(Clone, Copy)]
struct Programs {
    quad: glow::Program,
    volume: glow::Program,
    vao: glow::VertexArray,
}

/// Part of a picture placed in the painted area; both rectangles run 0..1 as left, top, right, bottom.
#[derive(Clone, Copy)]
pub struct Quad {
    pub tex: glow::Texture,
    pub lut: glow::Texture,
    pub layer: u32,
    pub dst: [f32; 4],
    pub src: [f32; 4],
    pub range: (f32, f32),
    pub rgb: bool,
    /// Added to what is there (channels laid over each other).
    pub add: bool,
}

/// A texture that is freed with `Gpu::free`.
pub struct Tex {
    pub id: glow::Texture,
    pub w: usize,
    pub h: usize,
    pub kind: Pixel,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    pub pan: [f32; 2],
    /// Field of view in degrees; 0 is a parallel projection.
    pub fov: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Camera { yaw: 30.0, pitch: -25.0, zoom: 1.0, pan: [0.0; 2], fov: 0.0 }
    }
}

impl Camera {
    /// Rows of the camera -> world rotation.
    pub fn rows(&self) -> [[f32; 3]; 3] {
        let ((sa, ca), (sb, cb)) = (self.yaw.to_radians().sin_cos(), self.pitch.to_radians().sin_cos());
        [[ca, sa * sb, sa * cb], [0.0, cb, -sb], [-sa, ca * sb, ca * cb]]
    }

    fn eye(&self, radius: f32) -> f32 {
        if self.fov > 0.5 { radius / (self.fov.to_radians() / 2.0).tan() } else { 0.0 }
    }

    pub fn scale(&self, size: [f32; 2], radius: f32) -> f32 {
        0.5 * size[0].min(size[1]) / radius * self.zoom
    }

    /// Where a point (µm from the centre) lands, from the middle of the view, and its depth.
    pub fn project(&self, p: [f32; 3], size: [f32; 2], radius: f32) -> [f32; 3] {
        let r = self.rows();
        let c: [f32; 3] = std::array::from_fn(|j| (0..3).map(|i| r[i][j] * p[i]).sum());
        let d = self.eye(radius);
        let k = self.scale(size, radius) * if d > 0.0 { d / (c[2] + d).max(1e-3) } else { 1.0 };
        [(c[0] - self.pan[0]) * k, (c[1] - self.pan[1]) * k, c[2]]
    }
}

#[derive(Clone, PartialEq)]
pub struct VolumeLook {
    pub camera: Camera,
    pub mode: i32,
    pub depth: bool,
    pub density: f32,
    pub threshold: f32,
    pub clip: (f32, f32),
    /// Per channel: shown, range as a fraction of full scale, colour.
    pub channels: Vec<(bool, f32, f32, [f32; 3])>,
    pub lut: glow::Texture,
    pub cmap: glow::Texture,
}

pub struct VolumeTex {
    id: glow::Texture,
    pub dims: [usize; 3],
    pub nch: usize,
    pub voxel: [f32; 3],
}

impl VolumeTex {
    pub fn half(&self) -> [f32; 3] {
        std::array::from_fn(|i| self.dims[i] as f32 * self.voxel[i] / 2.0)
    }
    pub fn radius(&self) -> f32 {
        self.half().iter().map(|v| v * v).sum::<f32>().sqrt()
    }
}

pub struct Gpu {
    pub gl: Arc<Gl>,
    prog: Programs,
    luts: HashMap<(usize, u32), glow::Texture>,
    target: Option<(glow::Framebuffer, glow::Texture, [i32; 2])>,
    drawn: Option<(VolumeLook, [i32; 2])>,
    pub max_side: usize,
}

fn formats(kind: Pixel) -> (u32, u32, u32) {
    match kind {
        Pixel::U8 => (glow::R8, glow::RED, glow::UNSIGNED_BYTE),
        Pixel::U16 => (glow::R16, glow::RED, glow::UNSIGNED_SHORT),
        Pixel::F32 => (glow::R32F, glow::RED, glow::FLOAT),
    }
}

/// What a stored value of 1.0 means in counts.
pub fn unit(kind: Pixel) -> f32 {
    match kind {
        Pixel::U8 => 255.0,
        Pixel::U16 => 65535.0,
        Pixel::F32 => 1.0,
    }
}

unsafe fn program(gl: &Gl, vert: &str, frag: &str) -> Result<glow::Program, String> {
    unsafe {
        let p = gl.create_program()?;
        for (kind, src) in [(glow::VERTEX_SHADER, vert), (glow::FRAGMENT_SHADER, frag)] {
            let s = gl.create_shader(kind)?;
            gl.shader_source(s, src);
            gl.compile_shader(s);
            if !gl.get_shader_compile_status(s) {
                return Err(gl.get_shader_info_log(s));
            }
            gl.attach_shader(p, s);
            gl.delete_shader(s);
        }
        gl.link_program(p);
        if gl.get_program_link_status(p) { Ok(p) } else { Err(gl.get_program_info_log(p)) }
    }
}

unsafe fn sampling(gl: &Gl, target: u32, min: u32, mag: u32) {
    unsafe {
        gl.tex_parameter_i32(target, glow::TEXTURE_MIN_FILTER, min as i32);
        gl.tex_parameter_i32(target, glow::TEXTURE_MAG_FILTER, mag as i32);
        for axis in [glow::TEXTURE_WRAP_S, glow::TEXTURE_WRAP_T, glow::TEXTURE_WRAP_R] {
            gl.tex_parameter_i32(target, axis, glow::CLAMP_TO_EDGE as i32);
        }
    }
}

impl Gpu {
    pub fn new(gl: Arc<Gl>) -> Result<Gpu, String> {
        unsafe {
            let prog = Programs {
                quad: program(&gl, QUAD_VERT, QUAD_FRAG)?,
                volume: program(&gl, FULL_VERT, include_str!("volume.frag"))?,
                vao: gl.create_vertex_array()?,
            };
            let max_side = gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE).max(2048) as usize;
            Ok(Gpu { gl, prog, luts: HashMap::new(), target: None, drawn: None, max_side })
        }
    }

    /// Space for `layers` pictures of one size.
    pub fn array(&self, w: usize, h: usize, layers: usize, kind: Pixel) -> Tex {
        let (internal, format, ty) = formats(kind);
        unsafe {
            let id = self.gl.create_texture().expect("no texture");
            self.gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(id));
            sampling(&self.gl, glow::TEXTURE_2D_ARRAY, glow::LINEAR, glow::LINEAR);
            self.gl.tex_image_3d(glow::TEXTURE_2D_ARRAY, 0, internal as i32, w as i32, h as i32, layers as i32, 0, format, ty, PixelUnpackData::Slice(None));
            Tex { id, w, h, kind }
        }
    }

    pub fn set_layer(&self, tex: &Tex, layer: usize, p: &Plane) {
        let (_, format, ty) = formats(tex.kind);
        unsafe {
            self.gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(tex.id));
            self.gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            self.gl.tex_sub_image_3d(glow::TEXTURE_2D_ARRAY, 0, 0, 0, layer as i32, p.w as i32, p.h as i32, 1, format, ty, PixelUnpackData::Slice(Some(&p.data)));
        }
    }

    /// One picture, sharp pixels when enlarged and averaged when reduced.
    pub fn picture(&self, p: &Plane) -> Tex {
        let t = self.array(p.w, p.h, 1, p.kind);
        self.set_layer(&t, 0, p);
        self.sharpen();
        t
    }

    pub fn picture_rgb(&self, w: usize, h: usize, data: &[u8]) -> Tex {
        unsafe {
            let id = self.gl.create_texture().expect("no texture");
            self.gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(id));
            sampling(&self.gl, glow::TEXTURE_2D_ARRAY, glow::LINEAR, glow::NEAREST);
            self.gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            self.gl.tex_image_3d(glow::TEXTURE_2D_ARRAY, 0, glow::RGB8 as i32, w as i32, h as i32, 1, 0, glow::RGB, glow::UNSIGNED_BYTE, PixelUnpackData::Slice(Some(data)));
            self.sharpen();
            Tex { id, w, h, kind: Pixel::U8 }
        }
    }

    fn sharpen(&self) {
        unsafe {
            self.gl.generate_mipmap(glow::TEXTURE_2D_ARRAY);
            sampling(&self.gl, glow::TEXTURE_2D_ARRAY, glow::LINEAR_MIPMAP_LINEAR, glow::NEAREST);
        }
    }

    pub fn free(&self, id: glow::Texture) {
        unsafe { self.gl.delete_texture(id) }
    }

    /// The colour table as a texture; `nm` matters only for the wavelength colours.
    pub fn lut(&mut self, lut: usize, nm: f64) -> glow::Texture {
        let key = (lut, if lut == crate::lut::WAVELENGTH { nm.round() as u32 } else { 0 });
        let gl = &self.gl;
        *self.luts.entry(key).or_insert_with(|| unsafe {
            let id = gl.create_texture().expect("no texture");
            gl.bind_texture(glow::TEXTURE_2D, Some(id));
            sampling(gl, glow::TEXTURE_2D, glow::LINEAR, glow::LINEAR);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            let t = crate::lut::table(lut, nm);
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGB8 as i32, 256, 1, 0, glow::RGB, glow::UNSIGNED_BYTE, PixelUnpackData::Slice(Some(t.as_flattened())));
            id
        })
    }

    /// Paints the pictures inside an egui paint callback, whose viewport is the painted area.
    pub fn painter(&self, quads: Vec<Quad>) -> impl Fn(PaintCallbackInfo, &eframe::egui_glow::Painter) + Send + Sync + 'static {
        let prog = self.prog;
        move |_, p| unsafe {
            let gl = p.gl();
            gl.use_program(Some(prog.quad));
            gl.bind_vertex_array(Some(prog.vao));
            let at = |n: &str| gl.get_uniform_location(prog.quad, n);
            gl.uniform_1_i32(at("pic").as_ref(), 0);
            gl.uniform_1_i32(at("lut").as_ref(), 1);
            let (dst, src, layer, range, rgb) = (at("dst"), at("src"), at("layer"), at("range"), at("rgb"));
            for q in &quads {
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(q.tex));
                gl.active_texture(glow::TEXTURE1);
                gl.bind_texture(glow::TEXTURE_2D, Some(q.lut));
                gl.blend_func(glow::ONE, if q.add { glow::ONE } else { glow::ZERO });
                gl.uniform_4_f32_slice(dst.as_ref(), &q.dst);
                gl.uniform_4_f32_slice(src.as_ref(), &q.src);
                gl.uniform_1_f32(layer.as_ref(), q.layer as f32);
                gl.uniform_2_f32(range.as_ref(), q.range.0, q.range.1);
                gl.uniform_1_i32(rgb.as_ref(), q.rgb as i32);
                gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            }
            gl.bind_texture(glow::TEXTURE_2D_ARRAY, None);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D_ARRAY, None);
        }
    }

    pub fn volume(&mut self, v: &Volume) -> VolumeTex {
        let gl = &self.gl;
        let format = [glow::RED, glow::RED, glow::RG, glow::RGBA, glow::RGBA][v.nch];
        let internal = match (v.nch, v.wide) {
            (1, false) => glow::R8,
            (2, false) => glow::RG8,
            (_, false) => glow::RGBA8,
            (1, true) => glow::R16,
            (2, true) => glow::RG16,
            (_, true) => glow::RGBA16,
        };
        let ty = if v.wide { glow::UNSIGNED_SHORT } else { glow::UNSIGNED_BYTE };
        self.drawn = None;
        unsafe {
            let id = gl.create_texture().expect("no texture");
            gl.bind_texture(glow::TEXTURE_3D, Some(id));
            sampling(gl, glow::TEXTURE_3D, glow::LINEAR, glow::LINEAR);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            let [w, h, d] = v.dims.map(|n| n as i32);
            gl.tex_image_3d(glow::TEXTURE_3D, 0, internal as i32, w, h, d, 0, format, ty, PixelUnpackData::Slice(Some(&v.data)));
            gl.bind_texture(glow::TEXTURE_3D, None);
            VolumeTex { id, dims: v.dims, nch: v.nch, voxel: v.voxel }
        }
    }

    pub fn free_volume(&self, v: VolumeTex) {
        self.free(v.id)
    }

    /// Ray-marches the volume into a picture of `size` pixels, or returns the last one when nothing changed.
    pub fn render_volume(&mut self, v: &VolumeTex, look: &VolumeLook, size: [i32; 2], steps: i32) -> glow::Texture {
        let gl = &self.gl;
        unsafe {
            if self.target.as_ref().is_none_or(|t| t.2 != size) {
                if let Some((f, t, _)) = self.target.take() {
                    gl.delete_framebuffer(f);
                    gl.delete_texture(t);
                }
                let tex = gl.create_texture().expect("no texture");
                gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(tex));
                sampling(gl, glow::TEXTURE_2D_ARRAY, glow::LINEAR, glow::LINEAR);
                gl.tex_image_3d(glow::TEXTURE_2D_ARRAY, 0, glow::RGBA8 as i32, size[0], size[1], 1, 0, glow::RGBA, glow::UNSIGNED_BYTE, PixelUnpackData::Slice(None));
                let fbo = gl.create_framebuffer().expect("no framebuffer");
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
                gl.framebuffer_texture_layer(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, Some(tex), 0, 0);
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                self.target = Some((fbo, tex, size));
                self.drawn = None;
            }
            let (fbo, tex, _) = self.target.unwrap();
            if self.drawn.as_ref().is_some_and(|d| d.0 == *look && d.1 == size) {
                return tex;
            }
            let p = self.prog.volume;
            let at = |n: &str| gl.get_uniform_location(p, n);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.viewport(0, 0, size[0], size[1]);
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            gl.use_program(Some(p));
            gl.bind_vertex_array(Some(self.prog.vao));
            for (i, (target, id, name)) in [(glow::TEXTURE_3D, v.id, "vol"), (glow::TEXTURE_2D, look.lut, "lut"), (glow::TEXTURE_2D, look.cmap, "cmap")].into_iter().enumerate() {
                gl.active_texture(glow::TEXTURE0 + i as u32);
                gl.bind_texture(target, Some(id));
                gl.uniform_1_i32(at(name).as_ref(), i as i32);
            }
            gl.active_texture(glow::TEXTURE0);
            let (radius, cam) = (v.radius(), &look.camera);
            let sz = size.map(|s| s as f32);
            for (n, r) in ["R0", "R1", "R2"].iter().zip(cam.rows()) {
                gl.uniform_3_f32_slice(at(n).as_ref(), &r);
            }
            gl.uniform_3_f32_slice(at("ext").as_ref(), &v.half());
            gl.uniform_3_f32_slice(at("sp").as_ref(), &v.voxel);
            gl.uniform_2_f32_slice(at("res").as_ref(), &sz);
            gl.uniform_2_f32_slice(at("pan").as_ref(), &cam.pan);
            gl.uniform_2_f32(at("clipf").as_ref(), look.clip.0, look.clip.1);
            for (n, f) in [("scale", cam.scale(sz, radius)), ("D", cam.eye(radius)), ("Rr", radius), ("density", look.density), ("thr", look.threshold)] {
                gl.uniform_1_f32(at(n).as_ref(), f);
            }
            for (n, i) in [("mode", look.mode), ("steps", steps), ("nch", v.nch as i32), ("depth", look.depth as i32)] {
                gl.uniform_1_i32(at(n).as_ref(), i);
            }
            let ch = |f: &dyn Fn(&(bool, f32, f32, [f32; 3])) -> f32, none: f32| -> [f32; 4] { std::array::from_fn(|i| look.channels.get(i).map_or(none, f)) };
            gl.uniform_4_f32_slice(at("chon").as_ref(), &ch(&|c| c.0 as i32 as f32, 0.0));
            gl.uniform_4_f32_slice(at("chmin").as_ref(), &ch(&|c| c.1, 0.0));
            gl.uniform_4_f32_slice(at("chmax").as_ref(), &ch(&|c| c.2, 1.0));
            for (i, n) in ["col0", "col1", "col2", "col3"].iter().enumerate() {
                gl.uniform_3_f32_slice(at(n).as_ref(), &look.channels.get(i).map_or([0.0; 3], |c| c.3));
            }
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            self.drawn = Some((look.clone(), size));
            tex
        }
    }
}
