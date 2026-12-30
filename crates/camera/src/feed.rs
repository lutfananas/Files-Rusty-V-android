//! Preview pictures on their way to the screen: sensor colours become RGB on the graphics chip.
use crate::rig::Frame;
use lumina::gfx::{Device, Image, Tex};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::{Acquire, Release}};

const SHADER: &str = "
struct U { m: vec4f, o: vec4f };
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var y: texture_2d<f32>;
@group(0) @binding(2) var c: texture_2d<f32>;
@group(0) @binding(3) var s: sampler;
struct V { @builtin(position) p: vec4f, @location(0) t: vec2f };
@vertex fn vs(@builtin(vertex_index) i: u32) -> V {
    let q = vec2f(f32(i & 1u), f32(i >> 1u)) * 2.0;
    let d = q - 0.5;
    var v: V;
    v.p = vec4f(q.x * 2.0 - 1.0, 1.0 - q.y * 2.0, 0.0, 1.0);
    v.t = vec2f(dot(u.m.xy, d), dot(u.m.zw, d)) + 0.5;
    return v;
}
@fragment fn fs(v: V) -> @location(0) vec4f {
    let l = textureSample(y, s, v.t).r;
    var k = textureSample(c, s, v.t).rg - 0.50196;
    k = select(k, k.yx, u.o.x > 0.5);
    return vec4f(l + 1.402 * k.y, l - 0.344136 * k.x - 0.714136 * k.y, l + 1.772 * k.x, 1.0);
}";

/// From the upright picture to the sensor's, both around their middles.
fn matrix(turn: i32, mirror: bool) -> [f32; 4] {
    let (s, c): (f32, f32) = match turn.rem_euclid(360) {
        90 => (1.0, 0.0),
        180 => (0.0, -1.0),
        270 => (-1.0, 0.0),
        _ => (0.0, 1.0),
    };
    let f = if mirror { -1.0 } else { 1.0 };
    [c * f, s, -s * f, c]
}

/// A piece of memory both sides reach. It is kept: asking the driver for a new one with every
/// picture takes longer than filling it.
struct Bridge {
    buf: wgpu::Buffer,
    /// The graphics chip is done with it.
    free: Arc<AtomicBool>,
}
pub struct Feed {
    pipe: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    buf: wgpu::Buffer,
    planes: Option<(wgpu::Texture, wgpu::Texture, wgpu::BindGroup)>,
    bridges: Vec<Bridge>,
    line: Vec<u8>,
    /// Pictures made so far. One nobody holds any more is used again.
    made: Vec<Arc<Tex>>,
}
impl Feed {
    pub fn new(d: &Device) -> Self {
        let m = d.device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("feed"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let pipe = d.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("feed"),
            layout: None,
            vertex: wgpu::VertexState { module: &m, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState { module: &m, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())] }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = d.device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let buf = d.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 32, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        Feed { pipe, sampler, buf, planes: None, bridges: vec![], line: vec![], made: vec![] }
    }
    /// The picture, upright, on the graphics chip. Meant for the thread the pictures come on: the
    /// one that draws has better things to do.
    pub fn show(&mut self, d: &Device, f: &Frame) -> Option<Arc<Tex>> {
        let (cw, ch) = (f.w / 2, f.h / 2);
        if f.w < 2 || f.h < 2 {
            return None;
        }
        if self.planes.as_ref().is_none_or(|p| (p.0.width(), p.0.height()) != (f.w, f.h)) {
            let y = d.texture(f.w, f.h, wgpu::TextureFormat::R8Unorm, 1, wgpu::TextureUsages::empty());
            let c = d.texture(cw, ch, wgpu::TextureFormat::Rg8Unorm, 1, wgpu::TextureUsages::empty());
            let e = |binding, resource| wgpu::BindGroupEntry { binding, resource };
            let (yv, cv) = (y.create_view(&Default::default()), c.create_view(&Default::default()));
            let bind = d.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.pipe.get_bind_group_layout(0),
                entries: &[e(0, self.buf.as_entire_binding()), e(1, wgpu::BindingResource::TextureView(&yv)), e(2, wgpu::BindingResource::TextureView(&cv)), e(3, wgpu::BindingResource::Sampler(&self.sampler))],
            });
            self.planes = Some((y, c, bind));
        }
        // Lines in the bridge start where the chip can take them.
        let (y_line, c_line) = (f.w.next_multiple_of(256), (cw * 2).next_multiple_of(256));
        let (c_at, size) = ((y_line * f.h) as usize, y_line as u64 * f.h as u64 + c_line as u64 * ch as u64);
        self.bridges.retain(|b| b.buf.size() == size);
        let n = self.bridges.iter().position(|b| b.free.load(Acquire)).unwrap_or_else(|| {
            let buf = d.device.create_buffer(&wgpu::BufferDescriptor { label: Some("bridge"), size, usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: true });
            self.bridges.push(Bridge { buf, free: Arc::new(AtomicBool::new(true)) });
            self.bridges.len() - 1
        });
        // Most phones keep both colours side by side, one of them first.
        let (u, v) = (f.u.as_ptr() as usize, f.v.as_ptr() as usize);
        let swap = f.c_step == 2 && u == v + 1;
        {
            let Ok(mut to) = self.bridges[n].buf.slice(..).get_mapped_range_mut() else { return None };
            let mut put = |at: usize, data: &[u8]| to.slice(at..at + data.len()).copy_from_slice(data);
            for r in 0..f.h as usize {
                let from = r * f.y_row;
                put(r * y_line as usize, f.y.get(from..from + f.w as usize)?);
            }
            let (wide, both) = (cw as usize * 2, if swap { f.v } else { f.u });
            for r in 0..ch as usize {
                let (from, at) = (r * f.c_row, c_at + r * c_line as usize);
                match both.get(from..from + wide) {
                    Some(l) if f.c_step == 2 && (swap || v == u + 1) => put(at, l),
                    // Apart; or the very last colour sample, which is often missing.
                    _ => {
                        self.line.clear();
                        for x in 0..cw as usize {
                            let i = from + x * f.c_step;
                            let (a, b) = (f.u.get(i).copied().unwrap_or(128), f.v.get(i).copied().unwrap_or(128));
                            self.line.extend(if swap { [b, a] } else { [a, b] });
                        }
                        put(at, &self.line);
                    }
                }
            }
        }
        let (yt, ct, bind) = self.planes.as_ref().unwrap();
        let (w, h) = if f.turn.rem_euclid(180) == 90 { (f.h, f.w) } else { (f.w, f.h) };
        self.made.retain(|t| (t.w, t.h) == (w, h));
        let into = self.made.iter().find(|t| Arc::strong_count(t) == 1).cloned().unwrap_or_else(|| {
            let t = d.wrap(d.texture(w, h, wgpu::TextureFormat::Rgba8Unorm, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC));
            self.made.push(t.clone());
            t
        });
        let m = matrix(f.turn, f.mirror);
        d.queue.write_buffer(&self.buf, 0, bytemuck::cast_slice(&[m[0], m[1], m[2], m[3], swap as u8 as f32, 0.0, 0.0, 0.0]));
        let b = &self.bridges[n];
        b.buf.unmap();
        let mut enc = d.device.create_command_encoder(&Default::default());
        for (t, offset, line, w, h) in [(yt, 0, y_line, f.w, f.h), (ct, c_at as u64, c_line, cw, ch)] {
            let layout = wgpu::TexelCopyBufferLayout { offset, bytes_per_row: Some(line), rows_per_image: None };
            enc.copy_buffer_to_texture(wgpu::TexelCopyBufferInfo { buffer: &b.buf, layout }, t.as_image_copy(), wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
        }
        {
            let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &into.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            p.set_pipeline(&self.pipe);
            p.set_bind_group(0, bind, &[]);
            p.draw(0..3, 0..1);
        }
        d.queue.submit([enc.finish()]);
        b.free.store(false, Release);
        let free = b.free.clone();
        b.buf.slice(..).map_async(wgpu::MapMode::Write, move |r| free.store(r.is_ok(), Release));
        Some(into)
    }
}

/// A small upright copy for the processor: for the tone guide, codes, depth and the veil.
pub fn small(f: &Frame, max: u32) -> Image {
    let quarter = f.turn.rem_euclid(180) == 90;
    let (uw, uh) = if quarter { (f.h, f.w) } else { (f.w, f.h) };
    let k = (uw.max(uh) as f32 / max as f32).max(1.0);
    let (w, h) = (((uw as f32 / k) as u32).max(1), ((uh as f32 / k) as u32).max(1));
    let m = matrix(f.turn, f.mirror);
    // Turned by quarters, so each side of the sensor follows one side of the picture alone. Tables
    // of the places to look at make this quick enough to do between two frames on screen.
    let n = (k as u32).clamp(1, 2);
    let line = |by_x: bool, a: f32, b: f32, size: u32| -> Vec<u32> {
        let (count, k) = if by_x { (w, a) } else { (h, b) };
        (0..count * n).map(|i| ((k * ((i as f32 + 0.5) / (count * n) as f32 - 0.5) + 0.5) * size as f32) as u32).map(|v| v.min(size - 1)).collect()
    };
    let along = line(!quarter, m[0], m[1], f.w);
    let down = line(quarter, m[2], m[3], f.h);
    let n = n as usize;
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h as usize {
        for x in 0..w as usize {
            let (a, d) = if quarter { (y, x) } else { (x, y) };
            let (a, d) = (&along[a * n..a * n + n], &down[d * n..d * n + n]);
            let mut l = 0;
            for sy in d {
                for sx in a {
                    l += f.y.get(*sy as usize * f.y_row + *sx as usize).copied().unwrap_or(0) as i32;
                }
            }
            let l = l / (n * n) as i32;
            let i = (d[0] as usize / 2) * f.c_row + (a[0] as usize / 2) * f.c_step;
            let (u, v) = (f.u.get(i).copied().unwrap_or(128) as i32 - 128, f.v.get(i).copied().unwrap_or(128) as i32 - 128);
            let c = |v: i32| v.clamp(0, 255) as u8;
            px.extend([c(l + ((359 * v) >> 8)), c(l - ((88 * u + 183 * v) >> 8)), c(l + ((454 * u) >> 8)), 255]);
        }
    }
    Image { w, h, px }
}
/// Packs an upright picture the way a sensor turned by `turn` would have seen it (NV12).
pub fn nv12(img: &Image, turn: i32, mirror: bool) -> (u32, u32, Vec<u8>, Vec<u8>) {
    let quarter = turn.rem_euclid(180) == 90;
    let (w, h) = if quarter { (img.h & !1, img.w & !1) } else { (img.w & !1, img.h & !1) };
    let m = matrix(turn, mirror);
    let rgb = |x: u32, y: u32| {
        // The matrix is a turn, so its opposite is its mirror image along the diagonal.
        let (a, b) = ((x as f32 + 0.5) / w as f32 - 0.5, (y as f32 + 0.5) / h as f32 - 0.5);
        let (s, t) = (m[0] * a + m[2] * b + 0.5, m[1] * a + m[3] * b + 0.5);
        let i = (((t * img.h as f32) as u32).min(img.h - 1) * img.w + ((s * img.w as f32) as u32).min(img.w - 1)) as usize * 4;
        [img.px[i] as f32, img.px[i + 1] as f32, img.px[i + 2] as f32]
    };
    let mut ys = Vec::with_capacity((w * h) as usize);
    let mut cs = Vec::with_capacity((w * h / 2) as usize);
    for y in 0..h {
        for x in 0..w {
            let [r, g, b] = rgb(x, y);
            ys.push((0.299 * r + 0.587 * g + 0.114 * b).round() as u8);
            if y % 2 == 0 && x % 2 == 0 {
                cs.push((128.0 - 0.168736 * r - 0.331264 * g + 0.5 * b).clamp(0.0, 255.0) as u8);
                cs.push((128.0 + 0.5 * r - 0.418688 * g - 0.081312 * b).clamp(0.0, 255.0) as u8);
            }
        }
    }
    (w, h, ys, cs)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn quarters(w: u32, h: u32) -> Image {
        // Red, green / blue, white: every turn and mirror looks different.
        let px = (0..w * h).flat_map(|i| match (i % w * 2 / w, i / w * 2 / h) { (0, 0) => [220, 20, 20, 255], (1, 0) => [20, 200, 20, 255], (0, 1) => [20, 20, 220, 255], _ => [240, 240, 240, 255] }).collect();
        Image { w, h, px }
    }
    #[test]
    fn every_way_a_sensor_sits_ends_upright() {
        let want = quarters(48, 64);
        let r = lumina::gfx::Renderer::new(&lumina::gfx::instance(), None).unwrap();
        let mut feed = Feed::new(&r.dev);
        for turn in [0, 90, 180, 270] {
            for mirror in [false, true] {
                let (w, h, y, c) = nv12(&want, turn, mirror);
                for planar in [false, true] {
                    let (us, vs): (Vec<u8>, Vec<u8>) = c.chunks(2).map(|p| (p[0], p[1])).unzip();
                    let f = Frame { w, h, y: &y, y_row: w as usize, u: if planar { &us } else { &c }, v: if planar { &vs } else { &c[1..] }, c_row: if planar { w / 2 } else { w } as usize, c_step: if planar { 1 } else { 2 }, turn, mirror, lens: 0, serial: 0, zoom: 1.0, time: 0, step: None };
                    let t = feed.show(&r.dev, &f);
                    let got = r.dev.read(&t.unwrap().tex).unwrap();
                    for (img, what) in [(&got, "chip"), (&small(&f, 64), "processor")] {
                        assert_eq!((img.w, img.h), (48, 64));
                        for (x, y) in [(10, 14), (38, 14), (10, 50), (38, 50)] {
                            let i = (y * 48 + x) * 4;
                            for k in 0..3 {
                                assert!((img.px[i + k] as i32 - want.px[i + k] as i32).abs() < 6, "{what} turn {turn} mirror {mirror} planar {planar} at {x},{y}: {:?} {:?}", &img.px[i..i + 3], &want.px[i..i + 3]);
                            }
                        }
                    }
                }
            }
        }
    }
}
