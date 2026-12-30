// UI renderer: one instanced uber-quad, liquid glass, and the backdrop blur chain.
struct Globals {
    viewport: vec4f, // w, h, scale, time
    light: vec4f,    // light direction x, y (follows gravity), dark theme (0/1), unused
};
@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var atlas: texture_2d<f32>;
@group(0) @binding(3) var color_atlas: texture_2d<f32>;
@group(0) @binding(4) var thumbs_s: texture_2d_array<f32>;
@group(0) @binding(5) var thumbs_l: texture_2d_array<f32>;
@group(0) @binding(6) var backdrop: texture_2d<f32>;
@group(1) @binding(0) var tex: texture_2d<f32>;

fn ndc(p: vec2f) -> vec4f {
    return vec4f(p.x / g.viewport.x * 2.0 - 1.0, 1.0 - p.y / g.viewport.y * 2.0, 0.0, 1.0);
}
fn corner(i: u32) -> vec2f { return vec2f(f32(i & 1u), f32((i >> 1u) & 1u)); }

// Rounded rectangle distance. Corners that are not full capsules use a
// superellipse, the "continuous corner" shape.
fn sd_rr(p: vec2f, half: vec2f, r_in: f32) -> f32 {
    let r = min(r_in, min(half.x, half.y));
    let q = abs(p) - half + r;
    let o = max(q, vec2f(0.0));
    var n = 2.0;
    if (r < min(half.x, half.y) * 0.92) { n = 2.45; }
    let len = pow(pow(o.x, n) + pow(o.y, n) + 1e-9, 1.0 / n);
    return min(max(q.x, q.y), 0.0) + len - r;
}

struct QOut {
    @builtin(position) pos: vec4f,
    @location(0) local: vec2f,
    @location(1) uv: vec2f,
    @location(2) @interpolate(flat) half: vec2f,
    @location(3) @interpolate(flat) color: vec4f,
    @location(4) @interpolate(flat) color2: vec4f,
    @location(5) @interpolate(flat) clip: vec4f,
    @location(6) @interpolate(flat) params: vec4f,
    @location(7) @interpolate(flat) extra: vec4f,
    @location(8) world: vec2f,
};

@vertex
fn quad_vs(@builtin(vertex_index) vi: u32,
    @location(0) rect: vec4f, @location(1) uv: vec4f, @location(2) color: vec4f,
    @location(3) color2: vec4f, @location(4) clip: vec4f, @location(5) params: vec4f,
    @location(6) extra: vec4f) -> QOut {
    var o: QOut;
    let c = corner(vi);
    var grow = 1.0;
    if (params.z > 5.5 && params.z < 6.5) { grow = extra.y * 2.0 + 1.0; }
    if (params.z > 0.5 && params.z < 2.5) { grow = 0.0; }
    let half = rect.zw * 0.5;
    var local = (c * 2.0 - 1.0) * (half + grow);
    let cs = cos(extra.x); let sn = sin(extra.x);
    var world = rect.xy + half + vec2f(local.x * cs - local.y * sn, local.x * sn + local.y * cs);
    if (extra.x == 0.0) {
        // Nothing is worked out for places that would be cut off anyway.
        world = clamp(world, clip.xy - 1.0, clip.xy + clip.zw + 1.0);
        local = world - rect.xy - half;
    }
    o.pos = ndc(world);
    o.world = world;
    o.local = local;
    let t = local / max(rect.zw, vec2f(0.001)) + 0.5;
    o.uv = mix(uv.xy, uv.zw, t);
    o.half = half; o.color = color; o.color2 = color2; o.clip = clip; o.params = params; o.extra = extra;
    return o;
}

fn cover(d: f32) -> f32 { return clamp(0.5 - d, 0.0, 1.0); }

fn clip_cover(w: vec2f, clip: vec4f, r: f32) -> f32 {
    let h = clip.zw * 0.5;
    return cover(sd_rr(w - clip.xy - h, h, r));
}

// Bicubic (B-spline) lookup in four bilinear taps; hides the blockiness of small mips.
fn bicubic(uv: vec2f, lod: f32) -> vec3f {
    let size = vec2f(textureDimensions(backdrop, i32(lod)));
    let st = uv * size - 0.5;
    let i = floor(st); let f = st - i;
    let w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0;
    let w1 = (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0;
    let w3 = f * f * f / 6.0;
    let w2 = 1.0 - w0 - w1 - w3;
    let s0 = w0 + w1; let s1 = w2 + w3;
    let p0 = (i - 0.5 + w1 / s0) / size; let p1 = (i + 1.5 + w3 / s1) / size;
    let l = floor(lod);
    return (textureSampleLevel(backdrop, smp, vec2f(p0.x, p0.y), l).rgb * s0.x
          + textureSampleLevel(backdrop, smp, vec2f(p1.x, p0.y), l).rgb * s1.x) * s0.y
         + (textureSampleLevel(backdrop, smp, vec2f(p0.x, p1.y), l).rgb * s0.x
          + textureSampleLevel(backdrop, smp, vec2f(p1.x, p1.y), l).rgb * s1.x) * s1.y;
}
fn blurred(uv: vec2f, lod: f32) -> vec3f {
    let l = clamp(lod, 0.0, 5.0);
    let a = floor(l);
    let f = l - a;
    let c = bicubic(uv, a);
    if (f < 0.01) { return c; }
    return mix(c, bicubic(uv, min(a + 1.0, 5.0)), f);
}

@fragment
fn quad_fs(i: QOut) -> @location(0) vec4f {
    let kind = i32(i.params.z + 0.5);
    let clip = clip_cover(i.world, i.clip, i.params.y);
    if (clip <= 0.0) { return vec4f(0.0); }
    let d = sd_rr(i.local, i.half, i.params.x);
    let alpha = i.extra.z * clip;
    var c = i.color;
    switch kind {
        case 1: { c.a *= textureSampleLevel(atlas, smp, i.uv, 0.0).r; return vec4f(c.rgb * c.a, c.a) * alpha; }
        case 2: { let t = textureSampleLevel(color_atlas, smp, i.uv, 0.0); return t * alpha * c.a; }
        case 3, 4: {
            var t: vec4f;
            if (kind == 3) { t = textureSampleLevel(thumbs_s, smp, i.uv, i32(i.params.w), i.extra.w); }
            else { t = textureSampleLevel(thumbs_l, smp, i.uv, i32(i.params.w), i.extra.w); }
            return vec4f(t.rgb * c.rgb, 1.0) * (cover(d) * alpha * c.a);
        }
        case 5: {
            let t = textureSampleLevel(tex, smp, i.uv, i.extra.w);
            // params.w = 1 paints a flat silhouette in the given colour.
            return vec4f(mix(t.rgb * c.rgb, c.rgb, i.params.w), 1.0) * (t.a * cover(d) * alpha * c.a);
        }
        case 6: {
            // Soft shadow: gaussian-like falloff of the distance field.
            let s = max(i.extra.y, 0.5);
            let a = 1.0 - smoothstep(-s, s * 1.6, d);
            return vec4f(c.rgb, 1.0) * (c.a * a * a * alpha);
        }
        case 7: {
            var t = i.local.y / max(i.half.y * 2.0, 0.001) + 0.5;
            if (i.params.w > 0.5) { t = i.local.x / max(i.half.x * 2.0, 0.001) + 0.5; }
            let m = mix(i.color, i.color2, smoothstep(0.0, 1.0, t));
            return vec4f(m.rgb, 1.0) * (m.a * cover(d) * alpha);
        }
        case 8: {
            // Progressive blur: strong at one edge, gone at the other.
            var t = clamp(i.local.y / (i.half.y * 2.0) + 0.5, 0.0, 1.0);
            if (i.params.w > 0.5) { t = 1.0 - t; }
            let k = 1.0 - smoothstep(0.30, 1.0, t);
            let b = blurred(i.world / g.viewport.xy, k * i.extra.w);
            let m = mix(b, i.color.rgb, i.color.a * k);
            return vec4f(m, 1.0) * (smoothstep(0.0, 0.32, k) * alpha);
        }
        case 9: {
            // Ring progress. color2.x = fraction, extra.y = stroke width.
            let r = i.half.x - i.extra.y * 0.5;
            let rd = abs(length(i.local) - r) - i.extra.y * 0.5;
            let ang = atan2(i.local.x, -i.local.y) / 6.2831853;
            let a = select(ang + 1.0, ang, ang >= 0.0);
            let on = select(0.0, 1.0, a <= i.color2.x);
            return vec4f(c.rgb, 1.0) * (c.a * cover(rd) * on * alpha);
        }
        default: {
            let bw = i.extra.y;
            var col = vec4f(c.rgb * c.a, c.a);
            if (bw > 0.0) {
                let inner = cover(d + bw);
                let bc = vec4f(i.color2.rgb * i.color2.a, i.color2.a);
                col = mix(bc, col, inner);
            }
            return col * (cover(d) * alpha);
        }
    }
}

// A picture without holes, edges or see-through parts: the least work there is. What it may cover
// is up to the scissors.
@fragment
fn plain_fs(i: QOut) -> @location(0) vec4f {
    return vec4f(textureSampleLevel(tex, smp, i.uv, 0.0).rgb, 1.0);
}

// The same with see-through parts; colours come multiplied by their opacity.
@fragment
fn sprite_fs(i: QOut) -> @location(0) vec4f {
    return textureSampleLevel(tex, smp, i.uv, 0.0) * i.extra.z;
}

// ---------------------------------------------------------------- liquid glass
struct GOut {
    @builtin(position) pos: vec4f,
    @location(0) world: vec2f,
    @location(1) @interpolate(flat) a: vec4f,
    @location(2) @interpolate(flat) b: vec4f,
    @location(3) @interpolate(flat) shape: vec4f,
    @location(4) @interpolate(flat) tint: vec4f,
    @location(5) @interpolate(flat) optic: vec4f,
    @location(6) @interpolate(flat) touch_: vec4f,
};

@vertex
fn glass_vs(@builtin(vertex_index) vi: u32,
    @location(0) a: vec4f,      // rect 1
    @location(1) b: vec4f,      // rect 2 (w = 0: none), melts into rect 1
    @location(2) shape: vec4f,  // radius 1, radius 2, melt distance, opacity
    @location(3) tint: vec4f,
    @location(4) optic: vec4f,  // bezel width, refraction, blur lod, shadow
    @location(5) touch_: vec4f  // touch x, y, radius, strength
) -> GOut {
    var lo = a.xy; var hi = a.xy + a.zw;
    if (b.z > 0.0) { lo = min(lo, b.xy); hi = max(hi, b.xy + b.zw); }
    let m = 26.0 * g.viewport.z;
    let w = mix(lo - m, hi + m, corner(vi));
    var o: GOut;
    o.pos = ndc(w); o.world = w; o.a = a; o.b = b; o.shape = shape; o.tint = tint; o.optic = optic; o.touch_ = touch_;
    return o;
}

fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = max(k - abs(a - b), 0.0) / max(k, 0.001);
    return min(a, b) - h * h * h * k * (1.0 / 6.0);
}

fn glass_d(p: vec2f, i: GOut) -> f32 {
    let ha = i.a.zw * 0.5;
    let da = sd_rr(p - i.a.xy - ha, ha, i.shape.x);
    if (i.b.z <= 0.0) { return da; }
    let hb = i.b.zw * 0.5;
    return smin(da, sd_rr(p - i.b.xy - hb, hb, i.shape.y), i.shape.z);
}

@fragment
fn glass_fs(i: GOut) -> @location(0) vec4f {
    let s = g.viewport.z;
    let d = glass_d(i.world, i);
    let op = i.shape.w;
    let dark = g.light.z;
    // Contact and ambient shadow, outside only.
    let sd = max(glass_d(i.world - vec2f(0.0, 3.0 * s), i), 0.0) / (20.0 * s);
    let shadow = i.optic.w * exp(-sd * sd * 5.0) * (1.0 - cover(d));
    if (d > 1.0) { return vec4f(0.0, 0.0, 0.0, shadow * op); }

    let e = 0.75;
    // Flat along the spine, where both differences vanish: no direction there.
    let grad = vec2f(glass_d(i.world + vec2f(e, 0.0), i) - glass_d(i.world - vec2f(e, 0.0), i),
                     glass_d(i.world + vec2f(0.0, e), i) - glass_d(i.world - vec2f(0.0, e), i));
    let n = grad / max(length(grad), 1e-3);
    // Height profile of a convex squircle bezel, then Snell refraction through it.
    let bezel = max(i.optic.x, 1.0);
    let t = clamp(-d / bezel, 0.0, 1.0);
    let u = 1.0 - t;
    let u4 = u * u * u * u;
    let h = pow(max(1.0 - u4, 0.0), 0.25);
    let slope = min(u * u * u / max(h * h * h, 0.04), 6.0);
    let th = atan(slope);
    let bend = tan(th - asin(sin(th) / 1.5));
    let disp = -n * bend * h * i.optic.y;
    let px = 1.0 / g.viewport.xy;
    let lod = i.optic.z * (0.45 + 0.55 * t);
    let uv = (i.world + disp) * px;
    var c = blurred(uv, lod);
    // A trace of dispersion, only where the bezel bends light hardest.
    let ca = disp * 0.07 * u;
    if (dot(ca, ca) > 0.2) {
        c.r = blurred(uv + ca * px, lod).r;
        c.b = blurred(uv - ca * px, lod).b;
    }
    // Vibrancy: lift saturation, then tint.
    let y = dot(c, vec3f(0.2126, 0.7152, 0.0722));
    c = clamp(mix(vec3f(y), c, 1.35), vec3f(0.0), vec3f(1.0));
    c = mix(c, i.tint.rgb, i.tint.a);

    // Lighting. The light follows gravity, so highlights slide as the phone tilts.
    let l = normalize(g.light.xy + 1e-5);
    let facing = dot(n, l);
    let rim = exp(-pow((d + 0.9 * s) / (0.75 * s), 2.0));
    let lit = pow(max(facing, 0.0), 2.0) * 0.85 + pow(max(-facing, 0.0), 3.0) * 0.5 + 0.12;
    let sheen = u4 * (max(facing, 0.0) * 0.10 + max(-facing, 0.0) * 0.05);
    let shade = u4 * u4 * max(-facing, 0.0) * 0.06;
    c += vec3f(rim * lit * mix(0.75, 0.55, dark) + sheen) - shade;
    // Touch glow spreads from the finger inside the material.
    if (i.touch_.w > 0.0) {
        let q = length(i.world - i.touch_.xy) / max(i.touch_.z, 1.0);
        c += vec3f(0.22 * i.touch_.w * exp(-q * q * 2.2));
    }
    let a = cover(d);
    let rgb = clamp(c, vec3f(0.0), vec3f(1.0));
    return vec4f(rgb * a, a + shadow * (1.0 - a)) * op;
}

