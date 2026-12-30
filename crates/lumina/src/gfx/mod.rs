//! GPU side: device setup, the draw list, and the passes that turn it into pixels.
mod photo;
mod text;
pub use photo::*;
pub use text::Layout;
use text::{ATLAS, COLOR_ATLAS, TextEngine};

use bytemuck::{Pod, Zeroable};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::{collections::HashMap, rc::Rc, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
pub const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}
impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn cx(&self) -> f32 {
        self.x + self.w * 0.5
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h * 0.5
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn inset(&self, d: f32) -> Rect {
        rect(self.x + d, self.y + d, (self.w - 2.0 * d).max(0.0), (self.h - 2.0 * d).max(0.0))
    }
    pub fn lerp(&self, o: &Rect, t: f32) -> Rect {
        let f = |a: f32, b: f32| a + (b - a) * t;
        rect(f(self.x, o.x), f(self.y, o.y), f(self.w, o.w), f(self.h, o.h))
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        rect(x, y, (self.right().min(o.right()) - x).max(0.0), (self.bottom().min(o.bottom()) - y).max(0.0))
    }
    /// Largest rectangle of aspect `a` centred in `self`.
    pub fn fit(&self, a: f32) -> Rect {
        let (w, h) = if self.w / self.h.max(0.01) > a { (self.h * a, self.h) } else { (self.w, self.w / a) };
        rect(self.cx() - w / 2.0, self.cy() - h / 2.0, w, h)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color(pub [f32; 4]);
impl Color {
    pub const WHITE: Color = Color([1.0; 4]);
    pub const BLACK: Color = Color([0.0, 0.0, 0.0, 1.0]);
    pub const fn hex(v: u32) -> Color {
        Color([(v >> 16 & 255) as f32 / 255.0, (v >> 8 & 255) as f32 / 255.0, (v & 255) as f32 / 255.0, 1.0])
    }
    pub fn a(self, a: f32) -> Color {
        Color([self.0[0], self.0[1], self.0[2], self.0[3] * a])
    }
    pub fn mix(self, o: Color, t: f32) -> Color {
        let mut c = [0.0; 4];
        for i in 0..4 {
            c[i] = self.0[i] + (o.0[i] - self.0[i]) * t;
        }
        Color(c)
    }
}

/// 8-bit RGBA picture in memory.
#[derive(Clone)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}
impl Image {
    /// Box-filtered resize; good for the large reductions thumbnails need.
    pub fn resized(&self, w: u32, h: u32) -> Image {
        let (w, h) = (w.max(1), h.max(1));
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            let y0 = y * self.h / h;
            let y1 = ((y + 1) * self.h).div_ceil(h).clamp(y0 + 1, self.h);
            for x in 0..w {
                let x0 = x * self.w / w;
                let x1 = ((x + 1) * self.w).div_ceil(w).clamp(x0 + 1, self.w);
                let mut s = [0u32; 4];
                for yy in y0..y1 {
                    let row = &self.px[((yy * self.w + x0) * 4) as usize..((yy * self.w + x1) * 4) as usize];
                    for p in row.chunks_exact(4) {
                        for i in 0..4 {
                            s[i] += p[i] as u32;
                        }
                    }
                }
                let n = (y1 - y0) * (x1 - x0);
                let o = ((y * w + x) * 4) as usize;
                for i in 0..4 {
                    px[o + i] = ((s[i] + n / 2) / n) as u8;
                }
            }
        }
        Image { w, h, px }
    }
    pub fn fit_within(&self, max: u32) -> Image {
        let m = self.w.max(self.h);
        if m <= max {
            return self.clone();
        }
        self.resized((self.w * max + m / 2) / m, (self.h * max + m / 2) / m)
    }
    pub fn crop(&self, x: u32, y: u32, w: u32, h: u32) -> Image {
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for r in y..y + h {
            let s = ((r * self.w + x) * 4) as usize;
            px.extend_from_slice(&self.px[s..s + (w * 4) as usize]);
        }
        Image { w, h, px }
    }
}

/// Device and queue. Workers hold a clone and upload pictures off the UI thread.
#[derive(Clone)]
pub struct Device {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub tex_layout: Arc<wgpu::BindGroupLayout>,
    pub photo: Arc<PhotoPipe>,
    pub max_dim: u32,
}

pub struct Tex {
    pub w: u32,
    pub h: u32,
    pub tex: wgpu::Texture,
    pub view: wgpu::TextureView,
    bind: wgpu::BindGroup,
    /// A small, very soft copy to put behind the picture.
    pub soft: Option<Arc<Tex>>,
}

impl Device {
    pub fn texture(&self, w: u32, h: u32, format: wgpu::TextureFormat, mips: u32, extra: wgpu::TextureUsages) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: mips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | extra,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
    }
    pub fn write(&self, tex: &wgpu::Texture, mip: u32, org: (u32, u32, u32), w: u32, h: u32, bpp: u32, data: &[u8]) {
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: tex,
                mip_level: mip,
                origin: wgpu::Origin3d { x: org.0, y: org.1, z: org.2 },
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * bpp), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
    }
    pub fn wrap(&self, tex: wgpu::Texture) -> Arc<Tex> {
        self.wrap_with(tex, None)
    }
    fn wrap_with(&self, tex: wgpu::Texture, soft: Option<Arc<Tex>>) -> Arc<Tex> {
        let view = tex.create_view(&Default::default());
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.tex_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }],
        });
        Arc::new(Tex { w: tex.width(), h: tex.height(), tex, view, bind, soft })
    }
    /// Uploads with one extra half-size mip so fitted photos do not shimmer.
    pub fn upload(&self, img: &Image) -> Arc<Tex> {
        self.upload_mips(img, 2)
    }
    /// The colours of a picture without its shapes.
    pub fn soften(&self, w: u32, h: u32, px: &[u8]) -> Arc<Tex> {
        const N: usize = 40;
        let (w, h) = (w as usize, h as usize);
        let mut v = vec![[0f32; 3]; N * N];
        for (i, c) in v.iter_mut().enumerate() {
            // Sixteen points of each cell are plenty.
            for k in 0..16 {
                let x = ((i % N * 4 + k % 4) * 2 + 1) * w / (N * 8);
                let y = ((i / N * 4 + k / 4) * 2 + 1) * h / (N * 8);
                let p = (y.min(h - 1) * w + x.min(w - 1)) * 4;
                (0..3).for_each(|j| c[j] += px[p + j] as f32 / 16.0);
            }
        }
        for _ in 0..3 {
            for step in [1, N] {
                let old = v.clone();
                for (i, c) in v.iter_mut().enumerate() {
                    let at = (i / step % N) as isize;
                    *c = [0.0; 3];
                    for d in -3..=3isize {
                        let o = &old[(i as isize + ((at + d).clamp(0, N as isize - 1) - at) * step as isize) as usize];
                        (0..3).for_each(|j| c[j] += o[j] / 7.0);
                    }
                }
            }
        }
        let px = v.iter().flat_map(|c| [c[0] as u8, c[1] as u8, c[2] as u8, 255]).collect();
        self.upload_mips(&Image { w: N as u32, h: N as u32, px }, 1)
    }
    /// A picture together with its soft copy.
    pub fn upload_soft(&self, img: &Image) -> Arc<Tex> {
        let soft = (img.w > 0 && img.h > 0).then(|| self.soften(img.w, img.h, &img.px));
        self.wrap_with(self.fill_mips(img, 2), soft)
    }
    pub fn upload_mips(&self, img: &Image, most: u32) -> Arc<Tex> {
        self.wrap(self.fill_mips(img, most))
    }
    fn fill_mips(&self, img: &Image, most: u32) -> wgpu::Texture {
        let img = &img.fit_within(self.max_dim);
        let mips = (img.w.min(img.h) / 32).max(1).ilog2().clamp(0, most - 1) + 1;
        let tex = self.texture(img.w, img.h, wgpu::TextureFormat::Rgba8Unorm, mips, wgpu::TextureUsages::empty());
        self.write(&tex, 0, (0, 0, 0), img.w, img.h, 4, &img.px);
        let mut last = None;
        for m in 1..mips {
            let half = last.as_ref().unwrap_or(img).resized(img.w >> m, img.h >> m);
            self.write(&tex, m, (0, 0, 0), half.w, half.h, 4, &half.px);
            last = Some(half);
        }
        tex
    }
    /// Replaces the contents of a texture that changes often: video frames and ink.
    pub fn refill(&self, w: u32, h: u32, px: &[u8], into: &mut Option<Arc<Tex>>) {
        if into.as_ref().is_none_or(|t| (t.w, t.h) != (w, h)) {
            *into = Some(self.wrap(self.texture(w, h, wgpu::TextureFormat::Rgba8Unorm, 1, wgpu::TextureUsages::empty())));
        }
        if let Some(t) = into {
            self.write(&t.tex, 0, (0, 0, 0), w, h, 4, px);
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default, Debug)]
struct Quad {
    rect: [f32; 4],
    uv: [f32; 4],
    color: [f32; 4],
    color2: [f32; 4],
    clip: [f32; 4],
    params: [f32; 4], // radius, clip radius, kind, layer
    extra: [f32; 4],  // rotation, border / softness, alpha, lod
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default, Debug)]
struct GlassInst {
    a: [f32; 4],
    b: [f32; 4],
    shape: [f32; 4],
    tint: [f32; 4],
    optic: [f32; 4],
    touch: [f32; 4],
}

/// A pane of liquid glass. Two shapes closer than `melt` flow into one.
#[derive(Clone, Copy)]
pub struct Glass {
    pub rect: Rect,
    pub radius: f32,
    pub other: Option<(Rect, f32)>,
    pub melt: f32,
    pub tint: Color,
    pub bezel: f32,
    pub refract: f32,
    pub blur: f32,
    pub shadow: f32,
    pub touch: Option<(f32, f32, f32)>, // x, y, strength
    pub alpha: f32,
}
impl Glass {
    pub fn new(r: Rect, radius: f32, tint: Color) -> Self {
        Glass { rect: r, radius, other: None, melt: 0.0, tint, bezel: 13.0, refract: 15.0, blur: 2.6, shadow: 0.17, touch: None, alpha: 1.0 }
    }
}

enum Cmd {
    Quads { range: std::ops::Range<u32>, tex: Option<Arc<Tex>> },
    Glass(std::ops::Range<u32>),
    Photo(usize),
    /// One quad and what it may cover, in pixels.
    Plain(u32, Arc<Tex>, [f32; 4]),
    /// The same for quads whose picture has see-through parts.
    Sprites(std::ops::Range<u32>, Arc<Tex>, [f32; 4]),
    Backdrop,
}

#[derive(Clone, Copy)]
struct State {
    s: f32,
    tx: f32,
    ty: f32,
    alpha: f32,
    clip: [f32; 4], // device pixels
    clip_r: f32,
    /// Turned about this point (device pixels) by this angle; not for glass and photos.
    turn: [f32; 3],
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// How a thumbnail is stored: the whole picture squeezed into a square cell.
#[derive(Clone, Copy)]
pub struct ThumbRef {
    pub large: bool,
    pub layer: u32,
}

/// Records one frame. Coordinates are points; `scale` turns them into pixels.
pub struct Canvas {
    pub scale: f32,
    pub w: f32,
    pub h: f32,
    pub text: TextEngine,
    quads: Vec<Quad>,
    glasses: Vec<GlassInst>,
    photos: Vec<(Arc<PhotoTex>, PhotoUniform)>,
    cmds: Vec<Cmd>,
    st: State,
    stack: Vec<State>,
}

impl Canvas {
    pub fn new(font_dirs: &[&str]) -> Self {
        let st = State { s: 1.0, tx: 0.0, ty: 0.0, alpha: 1.0, clip: [0.0; 4], clip_r: 0.0, turn: [0.0; 3] };
        Canvas { scale: 1.0, w: 0.0, h: 0.0, text: TextEngine::new(font_dirs), quads: vec![], glasses: vec![], photos: vec![], cmds: vec![], st, stack: vec![] }
    }
    pub fn begin(&mut self, w_px: u32, h_px: u32, scale: f32) {
        self.scale = scale;
        self.w = w_px as f32 / scale;
        self.h = h_px as f32 / scale;
        self.quads.clear();
        self.glasses.clear();
        self.photos.clear();
        self.cmds.clear();
        self.stack.clear();
        self.st = State { s: 1.0, tx: 0.0, ty: 0.0, alpha: 1.0, clip: [-9.0, -9.0, w_px as f32 + 18.0, h_px as f32 + 18.0], clip_r: 0.0, turn: [0.0; 3] };
        self.text.begin_frame();
    }
    pub fn screen(&self) -> Rect {
        rect(0.0, 0.0, self.w, self.h)
    }

    // -- state ----------------------------------------------------------------
    pub fn save(&mut self) {
        self.stack.push(self.st);
    }
    pub fn restore(&mut self) {
        self.st = self.stack.pop().expect("unbalanced restore");
    }
    /// Scale about a point and multiply opacity.
    pub fn zoom(&mut self, cx: f32, cy: f32, s: f32) {
        self.st.tx += cx * (1.0 - s) * self.st.s;
        self.st.ty += cy * (1.0 - s) * self.st.s;
        self.st.s *= s;
    }
    pub fn translate(&mut self, x: f32, y: f32) {
        self.st.tx += x * self.st.s;
        self.st.ty += y * self.st.s;
    }
    /// Turns shapes, text and icons drawn from here on about a point, clockwise.
    pub fn turn(&mut self, x: f32, y: f32, angle: f32) {
        let p = self.px(rect(x, y, 0.0, 0.0));
        self.st.turn = [p[0], p[1], angle];
    }
    pub fn fade(&mut self, a: f32) {
        self.st.alpha *= a.clamp(0.0, 1.0);
    }
    pub fn clip(&mut self, r: Rect, radius: f32) {
        let d = self.px(r);
        if radius > 0.0 {
            self.st.clip = d;
        } else {
            let o = rect(self.st.clip[0], self.st.clip[1], self.st.clip[2], self.st.clip[3]);
            let i = o.intersect(&rect(d[0], d[1], d[2], d[3]));
            self.st.clip = [i.x, i.y, i.w, i.h];
        }
        self.st.clip_r = radius * self.scale * self.st.s;
    }
    fn px(&self, r: Rect) -> [f32; 4] {
        let k = self.scale;
        let s = self.st.s;
        [(r.x * s + self.st.tx) * k, (r.y * s + self.st.ty) * k, r.w * s * k, r.h * s * k]
    }

    // -- primitives -----------------------------------------------------------
    fn push(&mut self, mut q: Quad, tex: Option<Arc<Tex>>) {
        if q.extra[2] <= 0.002 {
            return;
        }
        if self.st.turn[2] != 0.0 {
            let [x, y, a] = self.st.turn;
            let (dx, dy) = (q.rect[0] + q.rect[2] / 2.0 - x, q.rect[1] + q.rect[3] / 2.0 - y);
            let (s, c) = a.sin_cos();
            q.rect[0] = x + dx * c - dy * s - q.rect[2] / 2.0;
            q.rect[1] = y + dx * s + dy * c - q.rect[3] / 2.0;
            q.extra[0] += a;
        }
        let (r, c, m) = (q.rect, q.clip, q.extra[1] * 2.0 + if q.extra[0] != 0.0 { q.rect[2] + q.rect[3] } else { 0.0 });
        if r[0] - m > c[0] + c[2] || r[1] - m > c[1] + c[3] || r[0] + r[2] + m < c[0] || r[1] + r[3] + m < c[1] {
            return;
        }
        let n = self.quads.len() as u32;
        self.quads.push(q);
        if let Some(Cmd::Quads { range, tex: t }) = self.cmds.last_mut() {
            let same = match (&*t, &tex) {
                (_, None) => true,
                (None, Some(_)) => {
                    *t = tex.clone();
                    true
                }
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            };
            if same {
                range.end = n + 1;
                return;
            }
        }
        self.cmds.push(Cmd::Quads { range: n..n + 1, tex });
    }
    fn base(&self, r: Rect, radius: f32, kind: f32, c: Color) -> Quad {
        Quad {
            rect: self.px(r),
            uv: [0.0, 0.0, 1.0, 1.0],
            color: c.0,
            color2: [0.0; 4],
            clip: self.st.clip,
            params: [radius * self.st.s * self.scale, self.st.clip_r, kind, 0.0],
            extra: [0.0, 0.0, self.st.alpha, 0.0],
        }
    }
    pub fn rrect(&mut self, r: Rect, radius: f32, c: Color) {
        let q = self.base(r, radius, 0.0, c);
        self.push(q, None);
    }
    pub fn fill(&mut self, r: Rect, c: Color) {
        self.rrect(r, 0.0, c);
    }
    pub fn border(&mut self, r: Rect, radius: f32, fill: Color, bw: f32, bc: Color) {
        let mut q = self.base(r, radius, 0.0, fill);
        q.color2 = bc.0;
        q.extra[1] = bw * self.st.s * self.scale;
        self.push(q, None);
    }
    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), w: f32, c: Color) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = (dx * dx + dy * dy).sqrt() + w;
        let (cx, cy) = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        let mut q = self.base(rect(cx - l / 2.0, cy - w / 2.0, l, w), w / 2.0, 0.0, c);
        q.extra[0] = dy.atan2(dx);
        self.push(q, None);
    }
    pub fn shadow(&mut self, r: Rect, radius: f32, soft: f32, c: Color) {
        let mut q = self.base(r, radius, 6.0, c);
        q.extra[1] = soft * self.st.s * self.scale;
        self.push(q, None);
    }
    pub fn gradient(&mut self, r: Rect, radius: f32, top: Color, bottom: Color, horizontal: bool) {
        let mut q = self.base(r, radius, 7.0, top);
        q.color2 = bottom.0;
        q.params[3] = horizontal as u32 as f32;
        self.push(q, None);
    }
    pub fn ring(&mut self, cx: f32, cy: f32, radius: f32, width: f32, frac: f32, c: Color) {
        let mut q = self.base(rect(cx - radius, cy - radius, radius * 2.0, radius * 2.0), 0.0, 9.0, c);
        q.color2[0] = frac;
        q.extra[1] = width * self.st.s * self.scale;
        self.push(q, None);
    }
    /// Blur that is strongest at the top (or bottom) edge of `r` and fades away. Needs `backdrop`.
    pub fn edge_blur(&mut self, r: Rect, from_bottom: bool, lod: f32, tint: Color) {
        let mut q = self.base(r, 0.0, 8.0, tint);
        q.params[3] = from_bottom as u32 as f32;
        q.extra[3] = lod;
        self.push(q, None);
    }
    /// `uv` is the part of the picture to show.
    pub fn thumb(&mut self, t: ThumbRef, r: Rect, radius: f32, uv: [f32; 4], c: Color) {
        let mut q = self.base(r, radius, if t.large { 4.0 } else { 3.0 }, c);
        q.uv = uv;
        q.params[3] = t.layer as f32;
        let cell = if t.large { THUMB_L } else { THUMB_S } as f32;
        let density = cell * (uv[3] - uv[1]).abs() / q.rect[3].max(1.0);
        q.extra[3] = density.max(1.0).log2().min(1.0);
        self.push(q, None);
    }
    pub fn image(&mut self, tex: &Arc<Tex>, r: Rect, radius: f32, uv: [f32; 4], c: Color, rot: f32) {
        let mut q = self.base(r, radius, 5.0, c);
        q.uv = uv;
        q.extra[0] = rot;
        let density = tex.h as f32 * (uv[3] - uv[1]).abs() / q.rect[3].max(1.0);
        q.extra[3] = density.max(1.0).log2().min((tex.tex.mip_level_count() - 1) as f32);
        self.push(q, Some(tex.clone()));
    }

    /// A picture that hides all beneath it, much cheaper than [`Canvas::image`]. It is cut off at
    /// the edges of the clip, but not at its round corners; see [`Canvas::corners`].
    pub fn picture(&mut self, tex: &Arc<Tex>, r: Rect, rot: f32) {
        let mut q = self.base(r, 0.0, 5.0, Color([1.0; 4]));
        q.uv = [0.0, 0.0, 1.0, 1.0];
        q.extra[0] = rot;
        if q.clip[2] > 0.0 && q.clip[3] > 0.0 {
            self.cmds.push(Cmd::Plain(self.quads.len() as u32, tex.clone(), q.clip));
            self.quads.push(q);
        }
    }
    /// A picture with see-through parts, its colours already multiplied by its opacity. Cheap like
    /// [`Canvas::picture`], and like there the clip has no round corners.
    pub fn sprite(&mut self, tex: &Arc<Tex>, r: Rect, rot: f32, alpha: f32) {
        let mut q = self.base(r, 0.0, 5.0, Color([1.0; 4]));
        q.extra[0] = rot;
        q.extra[2] *= alpha;
        if q.extra[2] <= 0.002 || q.clip[2] <= 0.0 || q.clip[3] <= 0.0 {
            return;
        }
        // How far it reaches once it is turned.
        let (s, c) = (rot.sin().abs(), rot.cos().abs());
        let half = [(q.rect[2] * c + q.rect[3] * s) / 2.0, (q.rect[2] * s + q.rect[3] * c) / 2.0];
        for k in 0..2 {
            let mid = q.rect[k] + q.rect[k + 2] / 2.0;
            if mid + half[k] < q.clip[k] || mid - half[k] > q.clip[k] + q.clip[k + 2] {
                return;
            }
        }
        let n = self.quads.len() as u32;
        self.quads.push(q);
        match self.cmds.last_mut() {
            Some(Cmd::Sprites(range, t, clip)) if Arc::ptr_eq(t, tex) && *clip == q.clip => range.end = n + 1,
            _ => self.cmds.push(Cmd::Sprites(n..n + 1, tex.clone(), q.clip)),
        }
    }
    /// Rounds the corners of what was drawn in `r`, by painting what lies outside of them.
    pub fn corners(&mut self, r: Rect, radius: f32, c: Color) {
        let out = rect(r.x - radius, r.y - radius, r.w + 2.0 * radius, r.h + 2.0 * radius);
        for (x, y) in [(r.x, r.y), (r.right() - radius, r.y), (r.x, r.bottom() - radius), (r.right() - radius, r.bottom() - radius)] {
            self.save();
            self.clip(rect(x, y, radius, radius), 0.0);
            let mut q = self.base(out, radius * 2.0, 0.0, c.a(0.0));
            q.color2 = c.0;
            q.extra[1] = radius * self.scale * self.st.s;
            self.push(q, None);
            self.restore();
        }
    }

    /// The shape of a cut-out in one colour: its shadow or outline.
    pub fn silhouette(&mut self, tex: &Arc<Tex>, r: Rect, c: Color) {
        let mut q = self.base(r, 0.0, 5.0, c);
        q.params[3] = 1.0;
        self.push(q, Some(tex.clone()));
    }

    /// Freezes what is drawn so far as the backdrop for glass and edge blur.
    pub fn backdrop(&mut self) {
        self.cmds.push(Cmd::Backdrop);
    }
    /// From which line to which the glass looks at what is behind it, if it is blurred this much.
    fn looked_at(&self, most: f32, h: f32) -> Vec<(f32, f32)> {
        // Each step of the blur reaches twice as far as the one before.
        let far = 10.0 * most.max(0.0).ceil().exp2();
        let glass = self.glasses.iter().map(|g| {
            let two = if g.b[2] > 0.0 { (g.b[1], g.b[1] + g.b[3]) } else { (f32::MAX, f32::MIN) };
            let far = far + g.optic[1].abs() + 2.0;
            (g.a[1].min(two.0) - far, (g.a[1] + g.a[3]).max(two.1) + far)
        });
        let edges = self.quads.iter().filter(|q| q.params[2] == 8.0).map(|q| (q.rect[1] - far, q.rect[1] + q.rect[3] + far));
        let mut all: Vec<_> = glass.chain(edges).map(|(a, b)| (a.max(0.0), b.min(h))).filter(|(a, b)| a < b).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut v: Vec<(f32, f32)> = vec![];
        for (a, b) in all {
            match v.last_mut() {
                Some(l) if a <= l.1 => l.1 = l.1.max(b),
                _ => v.push((a, b)),
            }
        }
        v
    }
    pub fn glass(&mut self, g: Glass) {
        let k = self.scale * self.st.s;
        let max_r = |r: &Rect, rad: f32| rad.min(r.w / 2.0).min(r.h / 2.0) * k;
        let bezel = g.bezel.min(g.rect.w.min(g.rect.h) * 0.46);
        let (b, rb) = g.other.map_or(([0.0; 4], 0.0), |(r, rad)| (self.px(r), max_r(&r, rad)));
        let a = g.alpha * self.st.alpha;
        if a <= 0.002 || g.rect.w < 1.0 || g.rect.h < 1.0 {
            return;
        }
        let t = g.touch.map_or([0.0; 4], |(x, y, s)| {
            let p = self.px(rect(x, y, 0.0, 0.0));
            [p[0], p[1], 64.0 * k, s]
        });
        let n = self.glasses.len() as u32;
        self.glasses.push(GlassInst {
            a: self.px(g.rect),
            b,
            shape: [max_r(&g.rect, g.radius), rb, g.melt * k, a],
            tint: g.tint.0,
            optic: [bezel * k, g.refract * k, g.blur, g.shadow],
            touch: t,
        });
        if let Some(Cmd::Glass(r)) = self.cmds.last_mut() {
            r.end = n + 1;
        } else {
            self.cmds.push(Cmd::Glass(n..n + 1));
        }
    }
    /// Draws a developed photo into `r`.
    pub fn photo(&mut self, t: &Arc<PhotoTex>, r: Rect, radius: f32, params: &PhotoParams) {
        let mut u = params.uniform(t);
        u.rect = self.px(r);
        if radius > 0.0 {
            u.clip = u.rect;
            u.viewport[3] = radius * self.st.s * self.scale;
        } else {
            u.clip = self.st.clip;
            u.viewport[3] = self.st.clip_r;
        }
        u.viewport[0] = self.w * self.scale;
        u.viewport[1] = self.h * self.scale;
        u.viewport[2] = self.st.alpha;
        self.photos.push((t.clone(), u));
        self.cmds.push(Cmd::Photo(self.photos.len() - 1));
    }

    // -- text and icons -------------------------------------------------------
    pub fn measure(&mut self, s: &str, size: f32, weight: u16) -> f32 {
        self.text.layout(s, size * self.scale, weight, None, 1).w / self.scale
    }
    /// One line; `y` is the vertical centre. Returns the width.
    pub fn label(&mut self, s: &str, x: f32, y: f32, size: f32, weight: u16, c: Color, al: Align) -> f32 {
        self.label_max(s, x, y, size, weight, c, al, f32::INFINITY)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn label_max(&mut self, s: &str, x: f32, y: f32, size: f32, weight: u16, c: Color, al: Align, max: f32) -> f32 {
        let l = self.text.layout(s, size * self.scale, weight, max.is_finite().then_some(max * self.scale), 1);
        let (w, h) = (l.w / self.scale, l.h / self.scale);
        let x = match al {
            Align::Left => x,
            Align::Center => x - w / 2.0,
            Align::Right => x - w,
        };
        self.draw_layout(&l, x, y - h / 2.0, c);
        w
    }
    /// A title that shrinks a little before it is cut.
    pub fn label_fit(&mut self, s: &str, x: f32, y: f32, size: f32, weight: u16, c: Color, max: f32) -> f32 {
        let k = (0.98 * max / self.measure(s, size, weight).max(1.0)).clamp(0.74, 1.0);
        self.label_max(s, x, y, size * k, weight, c, Align::Left, max)
    }
    /// Wrapped text; `y` is the top. Returns the height.
    pub fn paragraph(&mut self, s: &str, r: Rect, size: f32, weight: u16, c: Color, al: Align, lines: u16) -> f32 {
        let l = self.text.layout(s, size * self.scale, weight, Some(r.w * self.scale), lines);
        let w = l.w / self.scale;
        let x = match al {
            Align::Left => r.x,
            Align::Center => r.cx() - w / 2.0,
            Align::Right => r.right() - w,
        };
        if al == Align::Center && l.lines.len() > 1 {
            // Each line is centred on its own.
            for (i, (from, lw)) in l.lines.iter().enumerate() {
                let to = l.lines.get(i + 1).map_or(l.glyphs.len(), |n| n.0);
                self.draw_glyphs(&l, *from..to, r.cx() - lw / 2.0 / self.scale, r.y, c);
            }
        } else {
            self.draw_layout(&l, x, r.y, c);
        }
        l.h / self.scale
    }
    fn draw_layout(&mut self, l: &Rc<Layout>, x: f32, y: f32, c: Color) {
        self.draw_glyphs(l, 0..l.glyphs.len(), x, y, c);
    }
    fn draw_glyphs(&mut self, l: &Rc<Layout>, part: std::ops::Range<usize>, x: f32, y: f32, c: Color) {
        let o = self.px(rect(x, y, 0.0, 0.0));
        let s = self.st.s;
        let (ox, oy) = if s == 1.0 { (o[0].round(), o[1].round()) } else { (o[0], o[1]) };
        if oy > self.st.clip[1] + self.st.clip[3] || oy + l.h * s < self.st.clip[1] {
            return;
        }
        for &(key, gx, gy) in &l.glyphs[part] {
            let Some(g) = self.text.glyph(key) else { continue };
            let mut q = self.base(Rect::default(), 0.0, if g.color { 2.0 } else { 1.0 }, c);
            q.rect = [ox + (gx + g.left) * s, oy + (gy - g.top) * s, g.w * s, g.h * s];
            q.uv = g.uv;
            self.push(q, None);
        }
    }
    /// Icon centred on a point, `size` points tall.
    pub fn icon(&mut self, name: &'static str, cx: f32, cy: f32, size: f32, c: Color) {
        let px = (size * self.scale).round().max(1.0) as u32;
        let Some(g) = self.text.icon(name, px) else { return };
        let mut q = self.base(rect(cx - size / 2.0, cy - size / 2.0, size, size), 0.0, 1.0, c);
        if self.st.s == 1.0 {
            q.rect = [q.rect[0].round(), q.rect[1].round(), px as f32, px as f32];
        }
        q.uv = g.uv;
        self.push(q, None);
    }
}

// ----------------------------------------------------------------- thumbnails
pub const THUMB_S: u32 = 128;
pub const THUMB_L: u32 = 448;
const CAP_S: u32 = 1024;
const CAP_L: u32 = 128;

struct Tier {
    cell: u32,
    tex: wgpu::Texture,
    slots: HashMap<u64, u32>,
    owner: Vec<(u64, u64)>, // key, last frame used
    free: Vec<u32>,
}
impl Tier {
    fn new(d: &wgpu::Device, cell: u32, cap: u32) -> Self {
        let tex = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("thumbs"),
            size: wgpu::Extent3d { width: cell, height: cell, depth_or_array_layers: cap },
            mip_level_count: 2,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        Tier { cell, tex, slots: HashMap::new(), owner: vec![(u64::MAX, 0); cap as usize], free: (0..cap).rev().collect() }
    }
}

/// Mip chain of a thumbnail cell, prepared on a worker.
pub struct ThumbData {
    pub large: bool,
    pub mips: [Image; 2],
}
impl ThumbData {
    pub fn new(img: &Image, large: bool) -> Self {
        let c = if large { THUMB_L } else { THUMB_S };
        let a = img.resized(c, c);
        let b = a.resized(c / 2, c / 2);
        ThumbData { large, mips: [a, b] }
    }
}

const SCENE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// The same with room above white, for screens that can show it.
pub const WIDE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const MIPS: u32 = 6;

/// How everything is drawn onto one kind of target.
struct Set {
    quad: wgpu::RenderPipeline,
    plain: wgpu::RenderPipeline,
    sprite: wgpu::RenderPipeline,
    glass: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    photo: wgpu::RenderPipeline,
}
impl Set {
    fn new(dev: &Device, main: &wgpu::BindGroupLayout, src: &wgpu::BindGroupLayout, ui: &wgpu::ShaderModule, blur: &wgpu::ShaderModule, format: wgpu::TextureFormat) -> Self {
        let d = &dev.device;
        Set {
            plain: pipeline(d, PipeDesc { layouts: &[Some(main), Some(&dev.tex_layout)], shader: ui, vs: "quad_vs", fs: "plain_fs", format, blend: false, vec4s: 7, strip: true }),
            sprite: pipeline(d, PipeDesc { layouts: &[Some(main), Some(&dev.tex_layout)], shader: ui, vs: "quad_vs", fs: "sprite_fs", format, blend: true, vec4s: 7, strip: true }),
            quad: pipeline(d, PipeDesc { layouts: &[Some(main), Some(&dev.tex_layout)], shader: ui, vs: "quad_vs", fs: "quad_fs", format, blend: true, vec4s: 7, strip: true }),
            glass: pipeline(d, PipeDesc { layouts: &[Some(main)], shader: ui, vs: "glass_vs", fs: "glass_fs", format, blend: true, vec4s: 6, strip: true }),
            down: pipeline(d, PipeDesc { layouts: &[Some(src)], shader: blur, vs: "blit_vs", fs: "down_fs", format, blend: false, vec4s: 0, strip: false }),
            photo: if format == SCENE { dev.photo.screen.clone() } else { dev.photo.also(d, format) },
        }
    }
}

struct Targets {
    w: u32,
    h: u32,
    wide: bool,
    scene: wgpu::TextureView,
    scene_tex: wgpu::Texture,
    pyramid: Vec<wgpu::TextureView>,
    down: Vec<wgpu::BindGroup>, // source for each pyramid level
    blit: wgpu::BindGroup,
    main: wgpu::BindGroup,
    /// The same for drawing into the blurred picture, which cannot be looked at meanwhile.
    early: wgpu::BindGroup,
}

pub struct Renderer {
    clocking: Option<Clocking>,
    /// Draws what lies behind the glass twice, small for the blur and once more onto the screen,
    /// instead of large into a picture of its own that is then copied. Worth it where that is
    /// little more than one picture.
    pub lean: bool,
    /// Seconds the last picture took to hand in.
    pub handing: f64,
    pub dev: Device,
    pub adapter: wgpu::Adapter,
    tiers: [Tier; 2],
    atlas: wgpu::Texture,
    color_atlas: wgpu::Texture,
    sampler: wgpu::Sampler,
    globals: wgpu::Buffer,
    main_layout: wgpu::BindGroupLayout,
    src_layout: wgpu::BindGroupLayout,
    set: Arc<Set>,
    /// For light above white; made when it is first wanted, away from the drawing thread.
    wide: Arc<std::sync::OnceLock<Set>>,
    asked: bool,
    ui_shader: wgpu::ShaderModule,
    blit: Option<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    blur_shader: wgpu::ShaderModule,
    dummy: Arc<Tex>,
    quad_buf: wgpu::Buffer,
    glass_buf: wgpu::Buffer,
    targets: Option<Targets>,
    frame: u64,
}

fn vbuf(d: &wgpu::Device, size: u64) -> wgpu::Buffer {
    d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

pub(crate) fn tex_entry(b: u32, dim: wgpu::TextureViewDimension) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: b,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: dim, multisampled: false },
        count: None,
    }
}
pub(crate) fn smp_entry(b: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: b,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

pub(crate) struct PipeDesc<'a> {
    pub layouts: &'a [Option<&'a wgpu::BindGroupLayout>],
    pub shader: &'a wgpu::ShaderModule,
    pub vs: &'a str,
    pub fs: &'a str,
    pub format: wgpu::TextureFormat,
    pub blend: bool,
    pub vec4s: usize,
    pub strip: bool,
}
pub(crate) fn pipeline(d: &wgpu::Device, p: PipeDesc) -> wgpu::RenderPipeline {
    let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: p.layouts, immediate_size: 0 });
    let attrs: Vec<wgpu::VertexAttribute> = (0..p.vec4s)
        .map(|i| wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: i as u64 * 16, shader_location: i as u32 })
        .collect();
    let vb = [Some(wgpu::VertexBufferLayout { array_stride: p.vec4s as u64 * 16, step_mode: wgpu::VertexStepMode::Instance, attributes: &attrs })];
    d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(p.fs),
        layout: Some(&layout),
        vertex: wgpu::VertexState { module: p.shader, entry_point: Some(p.vs), compilation_options: Default::default(), buffers: if p.vec4s > 0 { &vb } else { &[] } },
        primitive: wgpu::PrimitiveState {
            topology: if p.strip { wgpu::PrimitiveTopology::TriangleStrip } else { wgpu::PrimitiveTopology::TriangleList },
            ..Default::default()
        },
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: p.shader,
            entry_point: Some(p.fs),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: p.format,
                blend: p.blend.then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

pub fn instance() -> wgpu::Instance {
    let mut d = wgpu::InstanceDescriptor::new_without_display_handle();
    d.backends = wgpu::Backends::VULKAN | wgpu::Backends::GL;
    d.flags = wgpu::InstanceFlags::empty();
    wgpu::Instance::new(d)
}

/// Measures how long the graphics chip works on a picture, one at a time.
struct Clocking {
    set: wgpu::QuerySet,
    own: wgpu::Buffer,
    read: wgpu::Buffer,
    /// Nanoseconds per tick.
    tick: f64,
    busy: Arc<AtomicBool>,
    /// Seconds, evened out, as bits.
    spent: Arc<AtomicU64>,
}
impl Clocking {
    fn new(d: &Device) -> Option<Self> {
        if !d.device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let buf = |usage| d.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 16, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        Some(Clocking {
            set: d.device.create_query_set(&wgpu::QuerySetDescriptor { label: None, ty: wgpu::QueryType::Timestamp, count: 2 }),
            own: d.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 16, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false }),
            read: buf(wgpu::BufferUsages::MAP_READ),
            tick: d.queue.get_timestamp_period() as f64,
            busy: Default::default(),
            spent: Default::default(),
        })
    }
    /// After the picture was handed in.
    fn collect(&self) {
        let (busy, spent, read, tick) = (self.busy.clone(), self.spent.clone(), self.read.clone(), self.tick);
        self.read.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            if r.is_ok() {
                if let Ok(v) = read.slice(..).get_mapped_range() {
                    let t: [u64; 2] = bytemuck::pod_read_unaligned(&v);
                    let s = t[1].saturating_sub(t[0]) as f64 * tick * 1e-9;
                    let was = f64::from_bits(spent.load(Relaxed));
                    if s < 1.0 {
                        spent.store((if was > 0.0 { was + (s - was) * 0.2 } else { s }).to_bits(), Relaxed);
                    }
                }
                read.unmap();
            }
            busy.store(false, Relaxed);
        });
    }
}

impl Renderer {
    /// Seconds the graphics chip lately needed for a picture; 0 while not known.
    pub fn spent(&self) -> f64 {
        self.clocking.as_ref().map_or(0.0, |c| f64::from_bits(c.spent.load(Relaxed)))
    }
    pub fn new(inst: &wgpu::Instance, surface: Option<&wgpu::Surface>) -> anyhow::Result<Self> {
        let adapter = pollster::block_on(inst.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: surface,
            apply_limit_buckets: false,
        }))?;
        let info = adapter.get_info();
        log::info!("GPU: {} ({:?})", info.name, info.backend);
        let have = adapter.limits();
        let mut limits = wgpu::Limits::downlevel_defaults().using_resolution(have.clone());
        limits.max_texture_array_layers = CAP_S.min(have.max_texture_array_layers);
        limits.max_texture_dimension_3d = 256.min(have.max_texture_dimension_3d);
        limits.max_buffer_size = have.max_buffer_size;
        limits.max_inter_stage_shader_variables = have.max_inter_stage_shader_variables;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: None,
            required_features: adapter.features() & wgpu::Features::TIMESTAMP_QUERY,
            required_limits: limits.clone(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))?;
        use wgpu::TextureViewDimension as D;
        let tex_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[tex_entry(0, D::D2)] });
        let photo = Arc::new(PhotoPipe::new(&device, SCENE));
        let dev = Device { device, queue, tex_layout: Arc::new(tex_layout), photo, max_dim: limits.max_texture_dimension_2d.min(8192) };
        Ok(Self::on(dev, adapter, CAP_S.min(limits.max_texture_array_layers)))
    }
    /// A second renderer on the same GPU, for drawing films in the background. It shares
    /// textures with the first, except for thumbnails.
    pub fn beside(&self) -> impl FnOnce() -> Renderer + Send + 'static {
        let (dev, adapter) = (self.dev.clone(), self.adapter.clone());
        move || Self::on(dev, adapter, 2)
    }
    fn on(dev: Device, adapter: wgpu::Adapter, layers: u32) -> Self {
        use wgpu::TextureViewDimension as D;
        let device = dev.device.clone();
        let main_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                smp_entry(1),
                tex_entry(2, D::D2),
                tex_entry(3, D::D2),
                tex_entry(4, D::D2Array),
                tex_entry(5, D::D2Array),
                tex_entry(6, D::D2),
            ],
        });
        let src_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[tex_entry(0, D::D2), smp_entry(1)] });
        let ui = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("ui"), source: wgpu::ShaderSource::Wgsl(include_str!("ui.wgsl").into()) });
        let blur = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("blur"), source: wgpu::ShaderSource::Wgsl(include_str!("blur.wgsl").into()) });
        let set = Arc::new(Set::new(&dev, &main_layout, &src_layout, &ui, &blur, SCENE));
        let sampler = dev.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let e = wgpu::TextureUsages::empty();
        let atlas = dev.texture(ATLAS, ATLAS, wgpu::TextureFormat::R8Unorm, 1, e);
        let color_atlas = dev.texture(COLOR_ATLAS, COLOR_ATLAS, wgpu::TextureFormat::Rgba8Unorm, 1, e);
        let globals = dev.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 32, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let dummy = dev.upload(&Image { w: 1, h: 1, px: vec![255; 4] });
        Renderer {
            clocking: Clocking::new(&dev),
            lean: false,
            handing: 0.0,
            tiers: [Tier::new(&dev.device, THUMB_S, layers), Tier::new(&dev.device, THUMB_L, layers.min(CAP_L))],
            quad_buf: vbuf(&dev.device, 112 * 4096),
            glass_buf: vbuf(&dev.device, 96 * 64),
            atlas,
            color_atlas,
            sampler,
            globals,
            main_layout,
            src_layout,
            set,
            wide: Default::default(),
            asked: false,
            ui_shader: ui,
            blit: None,
            blur_shader: blur,
            dummy,
            targets: None,
            frame: 1,
            dev,
            adapter,
        }
    }

    // -- thumbnails -----------------------------------------------------------
    /// Best cached cell for a picture, preferring the requested tier.
    pub fn thumb(&mut self, key: u64, large: bool) -> Option<(ThumbRef, bool)> {
        for (n, l) in [large, !large].into_iter().enumerate() {
            let t = &mut self.tiers[l as usize];
            if let Some(&s) = t.slots.get(&key) {
                t.owner[s as usize].1 = self.frame;
                return Some((ThumbRef { large: l, layer: s }, n == 0));
            }
        }
        None
    }
    pub fn put_thumb(&mut self, key: u64, d: &ThumbData) {
        let frame = self.frame;
        let t = &mut self.tiers[d.large as usize];
        let slot = match t.slots.get(&key) {
            Some(&s) => s,
            None => match t.free.pop() {
                Some(s) => s,
                None => {
                    let s = (0..t.owner.len()).min_by_key(|&i| t.owner[i].1).unwrap() as u32;
                    // Everything is on screen right now: drop the new one rather than flicker.
                    if t.owner[s as usize].1 + 1 >= frame {
                        return;
                    }
                    let old = t.owner[s as usize].0;
                    t.slots.remove(&old);
                    s
                }
            },
        };
        t.slots.insert(key, slot);
        t.owner[slot as usize] = (key, frame);
        for (m, img) in d.mips.iter().enumerate() {
            self.dev.write(&t.tex, m as u32, (0, 0, slot), t.cell >> m, t.cell >> m, 4, &img.px);
        }
    }
    pub fn forget_thumb(&mut self, key: u64) {
        for t in &mut self.tiers {
            if let Some(s) = t.slots.remove(&key) {
                t.owner[s as usize] = (u64::MAX, 0);
                t.free.push(s);
            }
        }
    }

    /// Gets ready to draw above white. True once it can.
    pub fn widen(&mut self) -> bool {
        if !std::mem::replace(&mut self.asked, true) {
            let (cell, dev) = (self.wide.clone(), self.dev.clone());
            let (main, src, ui, blur) = (self.main_layout.clone(), self.src_layout.clone(), self.ui_shader.clone(), self.blur_shader.clone());
            std::thread::spawn(move || {
                cell.get_or_init(|| Set::new(&dev, &main, &src, &ui, &blur, WIDE));
            });
        }
        self.wide.get().is_some()
    }
    fn resize(&mut self, w: u32, h: u32, wide: bool) {
        if self.targets.as_ref().is_some_and(|t| t.w == w && t.h == h && t.wide == wide) {
            return;
        }
        let scene_format = if wide { WIDE } else { SCENE };
        let d = &self.dev.device;
        let scene_tex = self.dev.texture(w, h, scene_format, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let scene = scene_tex.create_view(&Default::default());
        let pyr = self.dev.texture((w / 2).max(64), (h / 2).max(64), scene_format, MIPS, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let pyramid: Vec<_> = (0..MIPS)
            .map(|m| pyr.create_view(&wgpu::TextureViewDescriptor { base_mip_level: m, mip_level_count: Some(1), ..Default::default() }))
            .collect();
        let src = |v: &wgpu::TextureView| {
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.src_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(v) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                ],
            })
        };
        let down = (0..MIPS as usize).map(|m| if m == 0 { src(&scene) } else { src(&pyramid[m - 1]) }).collect();
        let blit = src(&scene);
        let arr = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let views = [
            self.atlas.create_view(&Default::default()),
            self.color_atlas.create_view(&Default::default()),
            arr(&self.tiers[0].tex),
            arr(&self.tiers[1].tex),
            pyr.create_view(&Default::default()),
        ];
        let mut entries = vec![
            wgpu::BindGroupEntry { binding: 0, resource: self.globals.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
        ];
        for (i, v) in views.iter().enumerate() {
            entries.push(wgpu::BindGroupEntry { binding: i as u32 + 2, resource: wgpu::BindingResource::TextureView(v) });
        }
        let main = d.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &self.main_layout, entries: &entries });
        entries.pop();
        entries.push(wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(&self.dummy.view) });
        let early = d.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &self.main_layout, entries: &entries });
        self.targets = Some(Targets { w, h, wide, scene, scene_tex, pyramid, down, blit, main, early });
    }

    /// Runs the draw list and copies the result to `out` (if any). An `out` in `WIDE` gets
    /// light above white too, once `widen` said so.
    pub fn render(&mut self, cv: &mut Canvas, w: u32, h: u32, clear: Color, light: [f32; 3], out: Option<(&wgpu::TextureView, wgpu::TextureFormat)>) {
        self.frame += 1;
        let wide = out.is_some_and(|o| o.1 == WIDE) && self.wide.get().is_some();
        self.resize(w, h, wide);
        let q = &self.dev.queue;
        for u in cv.text.uploads.drain(..) {
            let (t, b) = if u.color { (&self.color_atlas, 4) } else { (&self.atlas, 1) };
            self.dev.write(t, 0, (u.x, u.y, 0), u.w, u.h, b, &u.data);
        }
        q.write_buffer(&self.globals, 0, bytemuck::cast_slice(&[w as f32, h as f32, cv.scale, 0.0, light[0], light[1], light[2], 0.0]));
        let (qb, gb): (&[u8], &[u8]) = (bytemuck::cast_slice(&cv.quads), bytemuck::cast_slice(&cv.glasses));
        if self.quad_buf.size() < qb.len() as u64 {
            self.quad_buf = vbuf(&self.dev.device, (qb.len() as u64).next_power_of_two().next_multiple_of(112));
        }
        if self.glass_buf.size() < gb.len() as u64 {
            self.glass_buf = vbuf(&self.dev.device, gb.len() as u64 * 2);
        }
        if !qb.is_empty() {
            q.write_buffer(&self.quad_buf, 0, qb);
        }
        if !gb.is_empty() {
            q.write_buffer(&self.glass_buf, 0, gb);
        }
        let photo_bind = self.dev.photo.prepare(&self.dev, cv.photos.iter().map(|p| &p.1));

        let t = self.targets.as_ref().unwrap();
        let set = if wide { self.wide.get().unwrap() } else { &*self.set };
        let mut enc = self.dev.device.create_command_encoder(&Default::default());
        // The first pass notes when it begins, the last one when it ends.
        let clocking = self.clocking.as_ref().filter(|c| out.is_some() && !c.busy.swap(true, Relaxed));
        let stamp = |first: bool, last: bool| clocking.filter(|_| first || last).map(|c| wgpu::RenderPassTimestampWrites { query_set: &c.set, beginning_of_pass_write_index: first.then_some(0), end_of_pass_write_index: last.then_some(1) });
        fn pass<'a>(enc: &'a mut wgpu::CommandEncoder, v: &wgpu::TextureView, load: wgpu::LoadOp<wgpu::Color>, stamp: Option<wgpu::RenderPassTimestampWrites>) -> wgpu::RenderPass<'a> {
            enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: v, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load, store: wgpu::StoreOp::Store } })],
                timestamp_writes: stamp,
                ..Default::default()
            })
        }
        let c = clear.0.map(|v| v as f64);
        let mut load = wgpu::LoadOp::Clear(wgpu::Color { r: c[0], g: c[1], b: c[2], a: 1.0 });
        let mut i = 0;
        if let Some((_, fmt)) = out
            && self.blit.as_ref().is_none_or(|b| b.0 != fmt)
        {
            let p = pipeline(&self.dev.device, PipeDesc { layouts: &[Some(&self.src_layout)], shader: &self.blur_shader, vs: "blit_vs", fs: "blit_fs", format: fmt, blend: false, vec4s: 0, strip: false });
            self.blit = Some((fmt, p));
        }
        // What comes after the last look behind the glass goes onto the screen itself, if that
        // takes the same pixels. It saves the chip from moving a whole screen in and out twice.
        let last = cv.cmds.iter().rposition(|c| matches!(c, Cmd::Backdrop)).map_or(0, |n| n + 1);
        let direct = out.filter(|o| !wide && o.1 == SCENE).map(|o| o.0);
        // `half`: into the picture for the blur, and there only from one line of the screen to another.
        let draw = |p: &mut wgpu::RenderPass, main: &wgpu::BindGroup, cmds: &[Cmd], half: Option<(f32, f32)>| {
            let all = [0.0, 0.0, w as f32, h as f32];
            let within = |[x, y, bw, bh]: [f32; 4]| {
                let (top, bottom) = half.unwrap_or((0.0, h as f32));
                let (tw, th) = if half.is_some() { ((w / 2).max(64), (h / 2).max(64)) } else { (w, h) };
                let (kx, ky) = (tw as f32 / w as f32, th as f32 / h as f32);
                let edge = |v: f32, k: f32, most: u32| ((v * k).round().max(0.0) as u32).min(most);
                let (l, r, t, b) = (edge(x, kx, tw), edge(x + bw, kx, tw), edge(y.max(top), ky, th), edge((y + bh).min(bottom), ky, th));
                (l < r && t < b).then(|| (l, t, r - l, b - t))
            };
            let Some(full) = within(all) else { return };
            p.set_scissor_rect(full.0, full.1, full.2, full.3);
            for c in cmds {
                match c {
                    Cmd::Quads { range, tex } => {
                        p.set_pipeline(&set.quad);
                        p.set_bind_group(0, main, &[]);
                        p.set_bind_group(1, &tex.as_ref().unwrap_or(&self.dummy).bind, &[]);
                        p.set_vertex_buffer(0, self.quad_buf.slice(..));
                        p.draw(0..4, range.clone());
                    }
                    Cmd::Glass(range) => {
                        p.set_pipeline(&set.glass);
                        p.set_bind_group(0, main, &[]);
                        p.set_vertex_buffer(0, self.glass_buf.slice(..));
                        p.draw(0..4, range.clone());
                    }
                    Cmd::Photo(n) => {
                        if let Some(b) = &photo_bind {
                            p.set_pipeline(&set.photo);
                            p.set_bind_group(0, b, &[PhotoPipe::offset(*n)]);
                            p.set_bind_group(1, &cv.photos[*n].0.bind, &[]);
                            p.draw(0..4, 0..1);
                        }
                    }
                    Cmd::Plain(_, tex, clip) | Cmd::Sprites(_, tex, clip) => {
                        if let Some(s) = within(*clip) {
                            let (range, pipe) = match c {
                                Cmd::Sprites(r, ..) => (r.clone(), &set.sprite),
                                Cmd::Plain(n, ..) => (*n..*n + 1, &set.plain),
                                _ => continue,
                            };
                            p.set_scissor_rect(s.0, s.1, s.2, s.3);
                            p.set_pipeline(pipe);
                            p.set_bind_group(0, main, &[]);
                            p.set_bind_group(1, &tex.bind, &[]);
                            p.set_vertex_buffer(0, self.quad_buf.slice(..));
                            p.draw(0..4, range);
                            p.set_scissor_rect(full.0, full.1, full.2, full.3);
                        }
                    }
                    Cmd::Backdrop => {}
                }
            }
        };
        let soften = |enc: &mut wgpu::CommandEncoder, levels: std::ops::Range<usize>, bands: &[(f32, f32)]| {
            for m in levels {
                let (mw, mh) = (((w / 2).max(64) >> m).max(1), ((h / 2).max(64) >> m).max(1));
                let mut p = pass(enc, &t.pyramid[m], wgpu::LoadOp::Clear(wgpu::Color::BLACK), None);
                p.set_pipeline(&set.down);
                p.set_bind_group(0, &t.down[m], &[]);
                for (top, bottom) in bands {
                    let line = |v: f32| (v / h as f32 * mh as f32).clamp(0.0, mh as f32);
                    let (a, b) = (line(*top).floor() as u32, line(*bottom).ceil() as u32);
                    if a < b {
                        p.set_scissor_rect(0, a, mw, b - a);
                        p.draw(0..3, 0..1);
                    }
                }
            }
        };
        let behind = &cv.cmds[..last.saturating_sub(1)];
        if let Some(v) = direct.filter(|_| self.lean && last > 0 && !behind.iter().any(|c| matches!(c, Cmd::Backdrop | Cmd::Glass(_)))) {
            // How blurred the glass wants it decides how small it has to get.
            let most = cv.glasses.iter().map(|g| g.optic[2]).chain(cv.quads.iter().filter(|q| q.params[2] == 8.0).map(|q| q.extra[3])).reduce(f32::max);
            if let Some(most) = most {
                let bands = cv.looked_at(most, h as f32);
                {
                    let mut p = pass(&mut enc, &t.pyramid[0], load, stamp(true, false));
                    for b in &bands {
                        draw(&mut p, &t.early, behind, Some(*b));
                    }
                }
                soften(&mut enc, 1..(most.max(0.0).ceil() as usize + 1).min(MIPS as usize), &bands);
            }
            draw(&mut pass(&mut enc, v, load, stamp(most.is_none(), true)), &t.main, &cv.cmds, None);
        } else {
            loop {
                let end = cv.cmds[i..].iter().position(|c| matches!(c, Cmd::Backdrop)).map_or(cv.cmds.len(), |n| i + n);
                {
                    let onto = direct.filter(|_| i >= last);
                    let mut p = match onto {
                        Some(v) if i > 0 => pass(&mut enc, v, wgpu::LoadOp::Clear(wgpu::Color::BLACK), stamp(false, true)),
                        _ => pass(&mut enc, onto.unwrap_or(&t.scene), load, stamp(i == 0, onto.is_some())),
                    };
                    if onto.is_some() && i > 0 {
                        p.set_pipeline(&self.blit.as_ref().unwrap().1);
                        p.set_bind_group(0, &t.blit, &[]);
                        p.draw(0..3, 0..1);
                    }
                    draw(&mut p, &t.main, &cv.cmds[i..end], None);
                }
                if end == cv.cmds.len() {
                    break;
                }
                i = end + 1;
                load = wgpu::LoadOp::Load;
                soften(&mut enc, 0..MIPS as usize, &[(0.0, h as f32)]);
            }
        }
        if let Some((view, _)) = out.filter(|_| direct.is_none()) {
            let mut p = pass(&mut enc, view, wgpu::LoadOp::Clear(wgpu::Color::BLACK), stamp(false, true));
            p.set_pipeline(&self.blit.as_ref().unwrap().1);
            p.set_bind_group(0, &t.blit, &[]);
            p.draw(0..3, 0..1);
        }
        if let Some(c) = clocking {
            enc.resolve_query_set(&c.set, 0..2, &c.own, 0);
            enc.copy_buffer_to_buffer(&c.own, 0, &c.read, 0, 16);
        }
        let from = std::time::Instant::now();
        self.dev.queue.submit([enc.finish()]);
        self.handing = from.elapsed().as_secs_f64();
        if let Some(c) = clocking {
            c.collect();
        }
    }

    /// Copies the last frame back; used by the lab for screenshots.
    pub fn screenshot(&self) -> anyhow::Result<Image> {
        let t = self.targets.as_ref().ok_or_else(|| anyhow::anyhow!("nothing drawn yet"))?;
        self.dev.read(&t.scene_tex)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_graphics_chip_is_timed() {
        let mut g = Renderer::new(&instance(), None).unwrap();
        let mut cv = Canvas::new(&[]);
        let t = g.dev.texture(320, 640, wgpu::TextureFormat::Rgba8Unorm, 1, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let v = t.create_view(&Default::default());
        for _ in 0..200 {
            cv.begin(320, 640, 1.0);
            g.render(&mut cv, 320, 640, Color::BLACK, [0.0, -1.0, 1.0], Some((&v, t.format())));
            std::thread::sleep(std::time::Duration::from_millis(3));
            if g.spent() > 0.0 {
                break;
            }
        }
        let on = g.clocking.is_some();
        assert!(!on || g.spent() > 1e-6 && g.spent() < 0.5, "{}", g.spent());
        println!("timed: {on}, {:.2} ms", g.spent() * 1e3);
    }
    #[test]
    fn drawn_twice_looks_the_same() {
        let mut g = Renderer::new(&instance(), None).unwrap();
        let mut cv = Canvas::new(&[]);
        let t = g.dev.texture(320, 640, SCENE, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let v = t.create_view(&Default::default());
        for blur in [None, Some(0.7), Some(3.0), Some(4.4)] {
            let mut draw = |lean: bool| {
                g.lean = lean;
                cv.begin(320, 640, 1.0);
                for n in 0..8 {
                    cv.gradient(rect(0.0, n as f32 * 80.0, 320.0, 80.0), 0.0, Color([0.1 * n as f32, 0.6, 0.2, 1.0]), Color([0.9, 0.1 * n as f32, 0.7, 1.0]), n % 2 == 0);
                }
                cv.backdrop();
                if let Some(blur) = blur {
                    cv.glass(Glass { blur, ..Glass::new(rect(60.0, 90.0, 180.0, 320.0), 30.0, Color([0.1, 0.1, 0.1, 0.4])) });
                }
                cv.fill(rect(20.0, 500.0, 100.0, 50.0), Color([1.0, 1.0, 1.0, 0.5]));
                g.render(&mut cv, 320, 640, Color([0.1, 0.2, 0.0, 1.0]), [0.0, -1.0, 1.0], Some((&v, SCENE)));
                g.dev.read(&t).unwrap()
            };
            let (a, b) = (draw(false), draw(true));
            let all = a.px.iter().zip(&b.px).map(|(a, b)| a.abs_diff(*b));
            let (most, sum) = (all.clone().max().unwrap(), all.map(|d| d as f64).sum::<f64>() / a.px.len() as f64);
            println!("{blur:?}: at most {most}, {sum:.3} on average");
            assert!(if blur.is_none() { most <= 1 } else { most <= 20 && sum < 0.5 }, "{blur:?}: {most} {sum}");
        }
    }
    #[test]
    fn plain_pictures_look_the_same() {
        let mut g = Renderer::new(&instance(), None).unwrap();
        let mut cv = Canvas::new(&[]);
        let t = g.dev.texture(320, 640, SCENE, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let v = t.create_view(&Default::default());
        let px = (0..80 * 60).flat_map(|i| [(i % 80 * 3) as u8, (i / 80 * 4) as u8, 90, 255]).collect();
        let tex = g.dev.upload_soft(&Image { w: 80, h: 60, px });
        for (rot, blur) in [(0.0, 0.7), (0.03, 0.7), (0.0, 3.0)] {
            let mut draw = |plain: bool| {
                g.lean = plain;
                cv.begin(320, 640, 1.0);
                let view = rect(0.0, 40.0, 320.0, 500.0);
                cv.save();
                cv.clip(view, 22.0);
                let r = rect(-40.0, 30.0, 420.0, 530.0);
                if plain { cv.picture(&tex, r, rot) } else { cv.image(&tex, r, 0.0, [0.0, 0.0, 1.0, 1.0], Color([1.0; 4]), rot) }
                cv.restore();
                if plain {
                    cv.corners(view, 22.0, Color::BLACK);
                }
                cv.backdrop();
                for y in [60.0, 480.0] {
                    cv.glass(Glass { blur, ..Glass::new(rect(20.0, y, 100.0, 50.0), 25.0, Color([0.1, 0.1, 0.1, 0.3])) });
                }
                g.render(&mut cv, 320, 640, Color::BLACK, [0.0, -1.0, 1.0], Some((&v, SCENE)));
                g.dev.read(&t).unwrap()
            };
            let (a, b) = (draw(false), draw(true));
            let all = a.px.iter().zip(&b.px).map(|(a, b)| a.abs_diff(*b));
            let (most, sum) = (all.clone().max().unwrap(), all.map(|d| d as f64).sum::<f64>() / a.px.len() as f64);
            println!("turned {rot}, blur {blur}: at most {most}, {sum:.3} on average");
            assert!(most <= 20 && sum < 0.4, "{rot} {blur}: {most} {sum}");
        }
    }
    #[test]
    fn straight_to_the_screen_looks_the_same() {
        let mut g = Renderer::new(&instance(), None).unwrap();
        let mut cv = Canvas::new(&[]);
        let t = g.dev.texture(320, 640, SCENE, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let v = t.create_view(&Default::default());
        for looks in 0..3 {
            let mut draw = |out: Option<(&wgpu::TextureView, wgpu::TextureFormat)>| {
                cv.begin(320, 640, 1.0);
                for n in 0..=looks {
                    let k = n as f32 * 60.0;
                    cv.fill(rect(20.0 + k, 30.0 + k, 150.0, 200.0), Color([0.2 + 0.3 * n as f32, 0.5, 0.9, 0.8]));
                    if n < looks {
                        cv.backdrop();
                    }
                    cv.glass(Glass::new(rect(60.0 + k, 90.0, 120.0, 90.0), 30.0, Color([0.1, 0.1, 0.1, 0.4])));
                }
                g.render(&mut cv, 320, 640, Color([0.1, 0.2, 0.0, 1.0]), [0.0, -1.0, 1.0], out);
                g.dev.read(if out.is_some() { &t } else { &g.targets.as_ref().unwrap().scene_tex }).unwrap()
            };
            let (a, b) = (draw(None), draw(Some((&v, SCENE))));
            let most = a.px.iter().zip(&b.px).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(most <= 1, "{looks}: {most}");
            assert!(a.px.chunks(4).any(|p| p[2] > 150));
        }
    }
}
