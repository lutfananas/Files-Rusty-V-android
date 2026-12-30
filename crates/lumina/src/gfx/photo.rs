//! Photo textures and the develop pass (live preview, filter previews, full-size export).
use super::{Device, Image, PipeDesc, Rect, Tex, pipeline, smp_entry, tex_entry};
use crate::{hdr::Gain, photo::Photo};
use bytemuck::{Pod, Zeroable};
use std::sync::{Arc, Mutex};

pub const LUT_N: u32 = 33;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default, Debug)]
pub struct PhotoUniform {
    pub viewport: [f32; 4],
    pub rect: [f32; 4],
    pub clip: [f32; 4],
    h: [[f32; 4]; 3],
    a: [[f32; 4]; 4],
    fx: [f32; 4],
    dim: [f32; 4],
    cam: [f32; 4],
    lens: [f32; 4],
    hdr: [f32; 4],
}

/// Everything the shader needs besides where to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhotoParams {
    /// Homography from output uv to source uv.
    pub h: [[f32; 3]; 3],
    pub exposure: f32,
    pub brilliance: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub contrast: f32,
    pub brightness: f32,
    pub black_point: f32,
    pub saturation: f32,
    pub vibrance: f32,
    pub warmth: f32,
    pub tint: f32,
    pub sharpness: f32,
    pub definition: f32,
    pub noise: f32,
    pub vignette: f32,
    pub look: f32,
    pub grain: f32,
    pub halation: f32,
    pub bloom: f32,
    /// Camera shift (x, y, towards the scene) and the nearness that stays in place.
    pub cam: [f32; 4],
    /// Largest blur disc as a part of the short side, and the nearness in focus.
    pub lens: [f32; 2],
    /// How much brighter than white the screen can be: 1 (or less) for an ordinary one.
    pub room: f32,
    /// Above 0: instead of the picture, its light beyond white, as a map for a file.
    pub map: f32,
}
pub const IDENTITY: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
impl Default for PhotoParams {
    fn default() -> Self {
        let mut p: PhotoParams = unsafe { std::mem::zeroed() }; // all fields are f32
        p.h = IDENTITY;
        p
    }
}
impl PhotoTex {
    pub fn has_light(&self) -> bool {
        self.gain.is_some()
    }
    /// How many stops full white stands for in its map of light beyond white.
    pub fn stops(&self) -> f32 {
        self.gain.as_ref().map_or(0.0, |g| g.cap[1])
    }
    pub fn has_near(&self) -> bool {
        self.near.is_some()
    }
}
impl PhotoParams {
    pub(super) fn uniform(&self, t: &PhotoTex) -> PhotoUniform {
        let (w, h) = (t.w, t.h);
        // Without a depth map there is nothing to move or blur by.
        let deep = t.near.is_some() as u8 as f32;
        let (hdr, top) = t.gain.as_ref().map_or(([0.0; 4], 0.0), |g| ([if self.map > 0.0 { 1.0 } else { g.weight(self.room) }, g.off[0], g.off[1], if self.map > 0.0 { 2.0 } else { 1.0 }], g.cap[1]));
        let r = |v: [f32; 3]| [v[0], v[1], v[2], 0.0];
        PhotoUniform {
            h: [r(self.h[0]), r(self.h[1]), r(self.h[2])],
            a: [
                [self.exposure, self.brilliance, self.highlights, self.shadows],
                [self.contrast, self.brightness, self.black_point, self.saturation],
                [self.vibrance, self.warmth, self.tint, self.sharpness],
                [self.definition, self.noise, self.vignette, self.look],
            ],
            fx: [self.grain, self.halation, self.bloom, 3.7],
            dim: [w as f32, h as f32, 0.0, 1.0],
            cam: [self.cam[0] * deep, self.cam[1] * deep, self.cam[2] * deep, self.cam[3]],
            lens: [self.lens[0] * deep, self.lens[1], top, 0.0],
            hdr,
            ..Default::default()
        }
    }
}

/// A photo ready for developing: pixels plus its edge-aware tone guide and highlight glow.
pub struct PhotoTex {
    pub w: u32,
    pub h: u32,
    pub src: Arc<Tex>,
    guide: wgpu::TextureView,
    glow: wgpu::TextureView,
    look: wgpu::TextureView,
    near: Option<wgpu::TextureView>,
    gain: Option<Light>,
    pub(super) bind: wgpu::BindGroup,
}

/// A gain map on the graphics chip.
#[derive(Clone)]
struct Light {
    view: wgpu::TextureView,
    off: [f32; 2],
    cap: [f32; 2],
}
impl Light {
    fn weight(&self, room: f32) -> f32 {
        crate::hdr::weight(self.cap, room)
    }
}

pub struct PhotoPipe {
    pub(super) screen: wgpu::RenderPipeline,
    shader: wgpu::ShaderModule,
    l0: wgpu::BindGroupLayout,
    l1: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    ubuf: Mutex<Option<(wgpu::Buffer, wgpu::BindGroup)>>,
}

pub fn half(v: f32) -> u16 {
    let b = v.to_bits();
    let e = ((b >> 23) & 255) as i32 - 112;
    let s = ((b >> 16) & 0x8000) as u16;
    if e <= 0 { s } else { s | ((e.min(30) as u16) << 10) | ((b >> 13) & 0x3ff) as u16 }
}

pub fn unhalf(v: u16) -> f32 {
    let e = (v >> 10 & 31) as u32;
    let s = (v as u32 & 0x8000) << 16;
    f32::from_bits(if e == 0 { s } else { s | (e + 112) << 23 | (v as u32 & 0x3ff) << 13 })
}

/// Separable box blur with edge clamping, O(1) per pixel.
pub fn box_blur(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut tmp = vec![0.0; w * h];
    let mut out = vec![0.0; w * h];
    let n = (2 * r + 1) as f32;
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        let at = |i: isize| row[i.clamp(0, w as isize - 1) as usize];
        let mut s: f32 = (-(r as isize)..=r as isize).map(at).sum();
        for x in 0..w {
            tmp[y * w + x] = s / n;
            s += at((x + r + 1) as isize) - at(x as isize - r as isize);
        }
    }
    // Columns are processed a row at a time to stay cache friendly.
    let row = |i: isize| i.clamp(0, h as isize - 1) as usize * w;
    let mut s = vec![0.0f32; w];
    for i in -(r as isize)..=r as isize {
        let o = row(i);
        for x in 0..w {
            s[x] += tmp[o + x];
        }
    }
    for y in 0..h {
        let (a, b) = (row((y + r + 1) as isize), row(y as isize - r as isize));
        for x in 0..w {
            out[y * w + x] = s[x] / n;
            s[x] += tmp[a + x] - tmp[b + x];
        }
    }
    out
}

pub fn luma8(p: &[u8]) -> f32 {
    (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32) / 255.0
}

/// Guided filter coefficients (a, b) of the luminance, plus a very wide blur of it.
/// `a * l + b` follows strong edges but flattens texture, so tone edits leave no halos.
pub fn guide(img: &Image) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    let (w, h) = (img.w as usize, img.h as usize);
    let l: Vec<f32> = img.px.chunks_exact(4).map(luma8).collect();
    let r = (w.max(h) / 32).max(2);
    let eps = 0.012;
    let mean = box_blur(&l, w, h, r);
    let sq: Vec<f32> = l.iter().map(|v| v * v).collect();
    let mean2 = box_blur(&sq, w, h, r);
    let a: Vec<f32> = mean.iter().zip(&mean2).map(|(m, m2)| { let v = (m2 - m * m).max(0.0); v / (v + eps) }).collect();
    let b: Vec<f32> = mean.iter().zip(&a).map(|(m, a)| m * (1.0 - a)).collect();
    let wide = box_blur(&box_blur(&l, w, h, r * 2), w, h, r * 2);
    (box_blur(&a, w, h, r), box_blur(&b, w, h, r), wide)
}

/// Blurred highlights for bloom and halation.
fn glow(img: &Image) -> Vec<u8> {
    let (w, h) = (img.w as usize, img.h as usize);
    let mut out = vec![255u8; w * h * 4];
    let r = (w.max(h) / 64).max(1);
    for c in 0..3 {
        let ch: Vec<f32> = img.px.chunks_exact(4).map(|p| {
            let k = ((luma8(p) - 0.68) / 0.32).clamp(0.0, 1.0);
            p[c] as f32 / 255.0 * k * k
        }).collect();
        let near = box_blur(&box_blur(&ch, w, h, r), w, h, r);
        let far = box_blur(&box_blur(&near, w, h, r * 4), w, h, r * 4);
        for i in 0..w * h {
            out[i * 4 + c] = ((near[i] * 0.55 + far[i] * 0.8).min(1.0) * 255.0) as u8;
        }
    }
    out
}

impl PhotoPipe {
    pub(super) fn new(d: &wgpu::Device, fmt: wgpu::TextureFormat) -> Self {
        use wgpu::TextureViewDimension as D;
        let l0 = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: None },
                count: None,
            }],
        });
        let l1 = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[tex_entry(0, D::D2), tex_entry(1, D::D2), tex_entry(2, D::D2), tex_entry(3, D::D3), smp_entry(4), tex_entry(5, D::D2), tex_entry(6, D::D2)],
        });
        let sh = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("photo"), source: wgpu::ShaderSource::Wgsl(include_str!("photo.wgsl").into()) });
        let screen = Self::on(d, &l0, &l1, &sh, fmt);
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, mipmap_filter: wgpu::MipmapFilterMode::Linear, ..Default::default() });
        PhotoPipe { screen, shader: sh, l0, l1, sampler, ubuf: Mutex::new(None) }
    }
    fn on(d: &wgpu::Device, l0: &wgpu::BindGroupLayout, l1: &wgpu::BindGroupLayout, shader: &wgpu::ShaderModule, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        pipeline(d, PipeDesc { layouts: &[Some(l0), Some(l1)], shader, vs: "vs", fs: "fs", format, blend: true, vec4s: 0, strip: true })
    }
    /// The same for another kind of target.
    pub(super) fn also(&self, d: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        Self::on(d, &self.l0, &self.l1, &self.shader, format)
    }
    pub(super) fn offset(i: usize) -> u32 {
        i as u32 * 256
    }
    pub(super) fn prepare<'a>(&self, dev: &Device, it: impl ExactSizeIterator<Item = &'a PhotoUniform>) -> Option<wgpu::BindGroup> {
        let n = it.len();
        if n == 0 {
            return None;
        }
        let mut data = vec![0u8; n * 256];
        for (i, u) in it.enumerate() {
            data[i * 256..i * 256 + size_of::<PhotoUniform>()].copy_from_slice(bytemuck::bytes_of(u));
        }
        let mut g = self.ubuf.lock().unwrap();
        if g.as_ref().is_none_or(|b| b.0.size() < data.len() as u64) {
            *g = Some(self.uniforms(dev, (data.len() as u64).next_power_of_two().max(4096)));
        }
        let (buf, bind) = g.as_ref().unwrap();
        dev.queue.write_buffer(buf, 0, &data);
        Some(bind.clone())
    }
    fn uniforms(&self, dev: &Device, size: u64) -> (wgpu::Buffer, wgpu::BindGroup) {
        let buf = dev.device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let bind = dev.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.l0,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &buf, offset: 0, size: wgpu::BufferSize::new(size_of::<PhotoUniform>() as u64) }),
            }],
        });
        (buf, bind)
    }
}

pub type Lut = Vec<[u8; 4]>;

impl Device {
    pub fn lut(&self, lut: &Lut) -> wgpu::TextureView {
        let size = wgpu::Extent3d { width: LUT_N, height: LUT_N, depth_or_array_layers: LUT_N };
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("look"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        self.queue.write_texture(
            tex.as_image_copy(),
            bytemuck::cast_slice(lut),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(LUT_N * 4), rows_per_image: Some(LUT_N) },
            size,
        );
        tex.create_view(&Default::default())
    }

    fn photo_bind(&self, src: Arc<Tex>, guide: wgpu::TextureView, glow: wgpu::TextureView, look: wgpu::TextureView, near: Option<wgpu::TextureView>, gain: Option<Light>) -> Arc<PhotoTex> {
        let e = |b, v| wgpu::BindGroupEntry { binding: b, resource: wgpu::BindingResource::TextureView(v) };
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.photo.l1,
            entries: &[
                e(0, &src.view),
                e(1, &guide),
                e(2, &glow),
                e(3, &look),
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&self.photo.sampler) },
                e(5, near.as_ref().unwrap_or(&glow)),
                e(6, gain.as_ref().map_or(&glow, |g| &g.view)),
            ],
        });
        Arc::new(PhotoTex { w: src.w, h: src.h, src, guide, glow, look, near, gain, bind })
    }

    /// Builds the develop inputs. Safe to call from a worker.
    pub fn photo_tex(&self, img: &Image, look: &wgpu::TextureView) -> Arc<PhotoTex> {
        self.photo_on(self.upload_mips(img, 6), img, look, None)
    }
    /// The same with everything the file knows.
    pub fn photo_full(&self, p: &Photo, look: &wgpu::TextureView) -> Arc<PhotoTex> {
        let src = if p.deep { self.wrap(self.fill_deep(p)) } else { self.upload_mips(p, 6) };
        self.photo_on(src, p, look, p.gain.as_ref().map(|g| self.light(g)))
    }
    fn light(&self, g: &Gain) -> Light {
        let t = self.texture(g.w, g.h, wgpu::TextureFormat::Rgba16Float, 1, wgpu::TextureUsages::empty());
        self.write(&t, 0, (0, 0, 0), g.w, g.h, 8, bytemuck::cast_slice(&g.px));
        Light { view: t.create_view(&Default::default()), off: g.off, cap: g.cap }
    }
    /// A picture that is already there, now with its light beyond white. For looking only.
    pub fn lit(&self, src: Arc<Tex>, g: &Gain) -> Arc<PhotoTex> {
        let none = self.upload_mips(&Image { w: 1, h: 1, px: vec![0; 4] }, 1).view.clone();
        let look = self.lut(&vec![[0; 4]; (LUT_N * LUT_N * LUT_N) as usize]);
        self.photo_bind(src, none.clone(), none, look, None, Some(self.light(g)))
    }
    /// The same light over a sharper copy of the picture.
    pub fn with_src(&self, p: &PhotoTex, src: Arc<Tex>) -> Arc<PhotoTex> {
        self.photo_bind(src, p.guide.clone(), p.glow.clone(), p.look.clone(), p.near.clone(), p.gain.clone())
    }
    /// Ten bits for each colour, with smaller copies.
    fn fill_deep(&self, p: &Photo) -> wgpu::Texture {
        let (mut w, mut h) = (p.w, p.h);
        let mips = (w.min(h) / 32).max(1).ilog2().clamp(0, 5) + 1;
        let t = self.texture(w, h, wgpu::TextureFormat::Rgb10a2Unorm, mips, wgpu::TextureUsages::empty());
        let one = |q: [u32; 3]| q[0] | q[1] << 10 | q[2] << 20 | 3 << 30;
        let mut px: Vec<u32> = p.px.chunks_exact(4).map(|p| one(crate::photo::ten(p))).collect();
        self.write(&t, 0, (0, 0, 0), w, h, 4, bytemuck::cast_slice(&px));
        for m in 1..mips {
            let (nw, nh) = (w / 2, h / 2);
            px = (0..nw * nh).map(|i| {
                let o = ((i / nw * 2) * w + i % nw * 2) as usize;
                let q = [px[o], px[o + 1], px[o + w as usize], px[o + w as usize + 1]];
                one(std::array::from_fn(|c| (q.iter().map(|v| v >> (c * 10) & 1023).sum::<u32>() + 2) / 4))
            }).collect();
            (w, h) = (nw, nh);
            self.write(&t, m, (0, 0, 0), w, h, 4, bytemuck::cast_slice(&px));
        }
        t
    }
    fn photo_on(&self, src: Arc<Tex>, img: &Image, look: &wgpu::TextureView, gain: Option<Light>) -> Arc<PhotoTex> {
        let small = img.fit_within(512);
        let (a, b, wide) = guide(&small);
        let mut px: Vec<u16> = Vec::with_capacity(a.len() * 4);
        for i in 0..a.len() {
            px.extend([half(a[i]), half(b[i]), half(wide[i]), 0]);
        }
        let e = wgpu::TextureUsages::empty();
        let g = self.texture(small.w, small.h, wgpu::TextureFormat::Rgba16Float, 1, e);
        self.write(&g, 0, (0, 0, 0), small.w, small.h, 8, bytemuck::cast_slice(&px));
        let tiny = small.fit_within(256);
        let gl = self.texture(tiny.w, tiny.h, wgpu::TextureFormat::Rgba8Unorm, 1, e);
        self.write(&gl, 0, (0, 0, 0), tiny.w, tiny.h, 4, &glow(&tiny));
        let (guide, glow) = (g.create_view(&Default::default()), gl.create_view(&Default::default()));
        self.photo_bind(src, guide, glow, look.clone(), None, gain)
    }
    pub fn with_look(&self, p: &PhotoTex, look: &wgpu::TextureView) -> Arc<PhotoTex> {
        self.photo_bind(p.src.clone(), p.guide.clone(), p.glow.clone(), look.clone(), p.near.clone(), p.gain.clone())
    }
    /// The next picture of a video. Its tone guide costs more than the picture, so it is only
    /// made anew when `fresh`.
    /// Without a `look` it keeps the one it has.
    pub fn film_tex(&self, into: &mut Option<Arc<PhotoTex>>, img: &Image, look: Option<&wgpu::TextureView>, fresh: bool) {
        let mut src = into.as_ref().map(|t| t.src.clone());
        let was = src.as_ref().map(Arc::as_ptr);
        self.refill(img.w, img.h, &img.px, &mut src);
        let Some(src) = src else { return };
        let same = was == Some(Arc::as_ptr(&src));
        match into {
            Some(_) if same && !fresh => {}
            _ => {
                let Some(look) = look.cloned().or_else(|| into.as_ref().map(|t| t.look.clone())) else { return };
                let small = img.fit_within(384);
                let t = self.photo_tex(&small, &look);
                *into = Some(self.photo_bind(src, t.guide.clone(), t.glow.clone(), look, None, None));
            }
        }
    }
    /// Adds a nearness map (0 far .. 1 close), which the camera moves and lens blur need.
    pub fn with_near(&self, p: &PhotoTex, w: u32, h: u32, v: &[f32]) -> Arc<PhotoTex> {
        let px: Vec<u16> = v.iter().map(|v| half(*v)).collect();
        let t = self.texture(w, h, wgpu::TextureFormat::R16Float, 1, wgpu::TextureUsages::empty());
        self.write(&t, 0, (0, 0, 0), w, h, 2, bytemuck::cast_slice(&px));
        self.photo_bind(p.src.clone(), p.guide.clone(), p.glow.clone(), p.look.clone(), Some(t.create_view(&Default::default())), p.gain.clone())
    }

    /// Renders at any size, strip by strip, so a 50 MP export needs little GPU memory.
    pub fn develop(&self, t: &PhotoTex, params: &PhotoParams, w: u32, h: u32) -> anyhow::Result<Image> {
        const STRIP: u32 = 1024;
        let sh = STRIP.min(h);
        let target = self.texture(w, sh, wgpu::TextureFormat::Rgba8Unorm, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let view = target.create_view(&Default::default());
        let (buf, bind) = self.photo.uniforms(self, 256);
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        let mut y = 0;
        while y < h {
            let mut u = params.uniform(t);
            let r = Rect { x: 0.0, y: -(y as f32), w: w as f32, h: h as f32 };
            u.rect = [r.x, r.y, r.w, r.h];
            u.clip = [-9.0, -9.0, w as f32 + 18.0, sh as f32 + 18.0];
            u.viewport = [w as f32, sh as f32, 1.0, 0.0];
            self.queue.write_buffer(&buf, 0, bytemuck::bytes_of(&u));
            let mut enc = self.device.create_command_encoder(&Default::default());
            {
                let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                    })],
                    ..Default::default()
                });
                p.set_pipeline(&self.photo.screen);
                p.set_bind_group(0, &bind, &[0]);
                p.set_bind_group(1, &t.bind, &[]);
                p.draw(0..4, 0..1);
            }
            self.queue.submit([enc.finish()]);
            let strip = self.read(&target)?;
            let rows = sh.min(h - y);
            px.extend_from_slice(&strip.px[..(rows * w * 4) as usize]);
            y += rows;
        }
        Ok(Image { w, h, px })
    }

    pub fn read(&self, t: &wgpu::Texture) -> anyhow::Result<Image> {
        Ok(Image { w: t.width(), h: t.height(), px: self.read_raw(t, 4)? })
    }
    /// The bytes of a texture with `bpp` of them for each pixel.
    pub fn read_raw(&self, t: &wgpu::Texture, bpp: u32) -> anyhow::Result<Vec<u8>> {
        let (w, h) = (t.width(), t.height());
        let stride = (w * bpp).next_multiple_of(256);
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (stride * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            t.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.queue.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        let map = buf.slice(..).get_mapped_range()?;
        let mut px = Vec::with_capacity((w * h * bpp) as usize);
        for y in 0..h {
            let o = (y * stride) as usize;
            px.extend_from_slice(&map[o..o + (w * bpp) as usize]);
        }
        Ok(px)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guide_keeps_edges_and_flattens_texture() {
        // Left dark with fine texture, right bright.
        let (w, h) = (128u32, 64u32);
        let px = (0..w * h).flat_map(|i| {
            let (x, y) = (i % w, i / w);
            let v = if x < w / 2 { 50 + ((x + y) % 2) as u8 * 12 } else { 200 };
            [v, v, v, 255]
        }).collect();
        let img = Image { w, h, px };
        let (a, b, _) = guide(&img);
        let base = |x: usize, y: usize| { let i = y * w as usize + x; a[i] * luma8(&img.px[i * 4..]) + b[i] };
        assert!((base(20, 30) - base(21, 30)).abs() < 0.01, "texture survives in the base");
        assert!(base(100, 30) - base(20, 30) > 0.5, "edge is lost");
    }
    #[test]
    fn half_floats() {
        assert_eq!(half(1.0), 0x3c00);
        assert_eq!(half(0.5), 0x3800);
        assert_eq!(half(0.0), 0);
    }
}
