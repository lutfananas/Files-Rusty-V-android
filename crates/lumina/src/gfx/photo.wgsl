// Photo develop pipeline: geometry, light, colour, detail, look and film effects in one pass.
// The same shader draws the live preview and the full-resolution export.
struct Photo {
    viewport: vec4f, // target w, h, alpha, clip radius
    rect: vec4f,     // destination rectangle in target pixels
    clip: vec4f,
    h0: vec4f, h1: vec4f, h2: vec4f, // homography rows: output uv -> source uv
    a0: vec4f, // exposure, brilliance, highlights, shadows
    a1: vec4f, // contrast, brightness, black point, saturation
    a2: vec4f, // vibrance, warmth, tint, sharpness
    a3: vec4f, // definition, noise reduction, vignette, look strength
    fx: vec4f, // grain, halation, bloom, seed
    dim: vec4f, // source w, h, background alpha, output aspect
    cam: vec4f, // camera shift x, y, towards the scene, nearness that stays in place
    lens: vec4f, // blur radius as a part of the short side, nearness in focus, most stops above white
    hdr: vec4f, // how much of the light above white counts, offsets below and above, mode: 0 none, 1 show, 2 write its map
};
@group(0) @binding(0) var<uniform> p: Photo;
@group(1) @binding(0) var src: texture_2d<f32>;
@group(1) @binding(1) var guide: texture_2d<f32>; // guided filter a, b; wide luma
@group(1) @binding(2) var glow: texture_2d<f32>;  // blurred highlights
@group(1) @binding(3) var look: texture_3d<f32>;
@group(1) @binding(4) var smp: sampler;
@group(1) @binding(5) var near: texture_2d<f32>; // 0 far .. 1 close
@group(1) @binding(6) var gain: texture_2d<f32>; // stops above the picture, for each colour

struct VOut { @builtin(position) pos: vec4f, @location(0) uv: vec2f, @location(1) world: vec2f };

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> VOut {
    let c = vec2f(f32(vi & 1u), f32((vi >> 1u) & 1u));
    let w = p.rect.xy + p.rect.zw * c;
    var o: VOut;
    o.pos = vec4f(w.x / p.viewport.x * 2.0 - 1.0, 1.0 - w.y / p.viewport.y * 2.0, 0.0, 1.0);
    o.uv = c; o.world = w;
    return o;
}

fn luma(c: vec3f) -> f32 { return dot(c, vec3f(0.2126, 0.7152, 0.0722)); }
fn to_lin(c: vec3f) -> vec3f {
    return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
}
fn to_srgb(c: vec3f) -> vec3f {
    let x = max(c, vec3f(0.0));
    return select(1.055 * pow(x, vec3f(1.0 / 2.4)) - 0.055, x * 12.92, x <= vec3f(0.0031308));
}
fn cbrt3(v: vec3f) -> vec3f { return sign(v) * pow(abs(v), vec3f(1.0 / 3.0)); }
fn oklab(c: vec3f) -> vec3f {
    let l = 0.4122214708 * c.r + 0.5363325363 * c.g + 0.0514459929 * c.b;
    let m = 0.2119034982 * c.r + 0.6806995451 * c.g + 0.1073969566 * c.b;
    let s = 0.0883024619 * c.r + 0.2817188376 * c.g + 0.6299787005 * c.b;
    let t = cbrt3(vec3f(l, m, s));
    return vec3f(0.2104542553 * t.x + 0.7936177850 * t.y - 0.0040720468 * t.z,
                 1.9779984951 * t.x - 2.4285922050 * t.y + 0.4505937099 * t.z,
                 0.0259040371 * t.x + 0.7827717662 * t.y - 0.8086757660 * t.z);
}
fn from_oklab(c: vec3f) -> vec3f {
    let l = c.x + 0.3963377774 * c.y + 0.2158037573 * c.z;
    let m = c.x - 0.1055613458 * c.y - 0.0638541728 * c.z;
    let s = c.x - 0.0894841775 * c.y - 1.2914855480 * c.z;
    let q = vec3f(l * l * l, m * m * m, s * s * s);
    return vec3f(4.0767416621 * q.x - 3.3077115913 * q.y + 0.2309699292 * q.z,
                 -1.2684380046 * q.x + 2.6097574011 * q.y - 0.3413193965 * q.z,
                 -0.0041960863 * q.x - 0.7034186147 * q.y + 1.7076147010 * q.z);
}

fn hash(q: vec2f) -> f32 {
    var a = fract(vec3f(q.xyx) * 0.1031);
    a += dot(a, a.yzx + 33.33);
    return fract((a.x + a.y) * a.z);
}
fn vnoise(q: vec2f) -> f32 {
    let i = floor(q); let f = fract(q);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2f(1.0, 0.0)), u.x),
               mix(hash(i + vec2f(0.0, 1.0)), hash(i + vec2f(1.0, 1.0)), u.x), u.y);
}

// Exposure in linear light, rolling into a soft shoulder instead of clipping.
fn expose(x: vec3f, ev: f32) -> vec3f {
    var l = to_lin(x) * exp2(ev);
    if (ev > 0.0) {
        let k = 0.72;
        l = select(k + (1.0 - k) * (1.0 - exp(-(l - k) / (1.0 - k))), l, l < vec3f(k));
    }
    return to_srgb(l);
}

// Of `have` stops of light above white, how many come back when a place gets darker by `ev`.
fn regain(have: vec3f, ev: f32) -> vec3f { let g = max(have, vec3f(0.0)); return g * ev / (g + ev + 1e-4); }

fn tone_base(b_in: f32) -> f32 {
    let bri = p.a0.y; let hi = p.a0.z; let sh = p.a0.w;
    var b = b_in;
    let inv = 1.0 - b;
    // Each weight is a smooth bump, so tones never cross over.
    let ws = b * inv * inv * inv * 3.2 + 0.06 * inv * inv * inv * inv * smoothstep(0.0, 0.08, b);
    let wh = b * b * b * inv * 3.0 + 0.04 * b * b * b * b * b * b;
    let ls = sh * 0.95 + bri * 0.62;
    let lh = hi * 0.95 - bri * 0.42;
    b += ws * ls * select(1.0, 0.5, ls < 0.0);
    b += wh * lh * select(0.75, 1.0, lh < 0.0);
    return clamp(b, 0.0, 1.0);
}

// Where the photo point seen at `o` lies once the camera has moved: the first surface,
// nearest first, that the line of sight meets.
fn parallax(o: vec2f) -> vec2f {
    let q = o - 0.5;
    var last = 1.0; var last_h = 0.0; var at = o;
    for (var i = 0; i <= 40; i++) {
        let d = 1.0 - f32(i) / 40.0;
        let e = d - p.cam.w;
        let x = 0.5 + (q - p.cam.xy * e) / (1.0 + p.cam.z * e);
        let gap = textureSampleLevel(near, smp, x, 0.0).r - d;
        if (gap >= 0.0) {
            // Between the last two steps, by where the lines cross.
            let t = select(gap / (gap - last_h), 0.0, i == 0);
            let f = mix(d, last, clamp(t, 0.0, 1.0)) - p.cam.w;
            return 0.5 + (q - p.cam.xy * f) / (1.0 + p.cam.z * f);
        }
        last = d; last_h = gap; at = x;
    }
    return at;
}

fn confusion(d: f32) -> f32 {
    // A little depth around the subject stays sharp.
    let e = abs(d - p.lens.y);
    return clamp((e - 0.05) * 2.4, 0.0, 1.0) * p.lens.x;
}
// Lens blur: what is out of focus spreads into a disc; bright spots keep their light.
fn bokeh(s: vec2f, lod: f32) -> vec3f {
    let short = min(p.dim.x, p.dim.y);
    let d0 = textureSampleLevel(near, smp, s, 0.0).r;
    let c0 = confusion(d0);
    let big = p.lens.x * short;
    let l = clamp(log2(max(big * 0.24, 1.0)) - 0.6, lod, 5.0);
    var sum = textureSampleLevel(src, smp, s, lod).rgb; var n = 1.0;
    let turn = hash(s * p.dim.xy) * 6.2831853;
    for (var i = 0; i < 72; i++) {
        let r = sqrt((f32(i) + 0.5) / 72.0) * big;
        let a = f32(i) * 2.3999632 + turn * 0.12;
        let q = s + vec2f(cos(a), sin(a)) * r / p.dim.xy;
        let d = textureSampleLevel(near, smp, q, 0.0).r;
        var c = confusion(d);
        // What lies behind must not run over what is in front of it.
        if (d < d0) { c = min(c, c0 * 2.0); }
        let w = smoothstep(r - big * 0.09 - 0.5, r + big * 0.04 + 0.5, c * short);
        // Small discs read finer levels, so nothing sharp turns soft.
        let g = textureSampleLevel(src, smp, q, min(l, max(log2(max(c * short * 0.24, 1.0)) - 0.6, lod))).rgb;
        let k = w * (1.0 + 5.0 * smoothstep(0.80, 1.0, luma(g)));
        sum += g * k; n += k;
    }
    return mix(textureSampleLevel(src, smp, s, lod).rgb, sum / n, smoothstep(0.0, 1.5, max(c0 * short, n * 0.02 * big)));
}

fn develop(s: vec2f, out_uv: vec2f, lod: f32) -> vec3f {
    let texel = exp2(lod) / p.dim.xy;
    var c = textureSampleLevel(src, smp, s, lod).rgb;
    if (p.lens.x > 0.0) { c = bokeh(s, lod); }
    let nr = p.a3.y; let sharp = p.a2.w;
    if (nr > 0.0 || sharp != 0.0) {
        var sum = c; var wsum = 1.0; var avg = c;
        let sig = 90.0 - 72.0 * nr;
        for (var k = 0; k < 8; k++) {
            let ang = f32(k) * 0.7853982;
            let r = select(1.0, 2.0, (k & 1) == 1);
            let q = textureSampleLevel(src, smp, s + vec2f(cos(ang), sin(ang)) * r * texel, lod).rgb;
            let dq = q - c;
            let w = exp(-dot(dq, dq) * sig);
            sum += q * w; wsum += w; avg += q;
        }
        let smoothc = sum / wsum;
        avg = avg / 9.0;
        c = mix(c, smoothc, min(nr * 1.2, 1.0));
        let dl = luma(c) - luma(avg);
        // Coring keeps noise from being sharpened; the clamp keeps halos away.
        c += clamp(sign(dl) * max(abs(dl) - 0.004, 0.0) * sharp * 2.4, -0.09, 0.09);
    }

    let gf = textureSampleLevel(guide, smp, s, 0.0);
    var wide = gf.z;
    let raw_l = luma(c);
    var base = clamp(gf.x * raw_l + gf.y, 0.0, 1.0);

    let lit = p.hdr.w > 0.0;
    var up = vec3f(0.0);
    if (lit) {
        up = textureSampleLevel(gain, smp, s, 0.0).rgb;
        // Darker: what was too bright for the picture comes back into it.
        let dark = max(-p.a0.x * 1.6, 0.0) + max(-p.a0.z, 0.0) * 0.9 * smoothstep(0.5, 0.95, base);
        if (dark > 0.0) {
            let back = regain(up, dark);
            let calm = max(-p.a0.z, 0.0) * 0.9 * smoothstep(0.5, 0.95, base);
            c = to_srgb(to_lin(c) * exp2(back - calm));
            up -= back;
        }
        // Brighter: what the shoulder holds back moves above white instead.
        if (p.a0.x > 0.0) {
            let l = to_lin(c) * exp2(p.a0.x * 1.6);
            up = min(up + max(log2((l + 0.01) / (to_lin(expose(c, p.a0.x * 1.6)) + 0.01)), vec3f(0.0)), vec3f(max(p.lens.z, 0.0)));
        }
        // A look decides about colour, also up there.
        up = mix(up, vec3f(luma(up)), max(p.a3.w, clamp(-p.a1.w, 0.0, 1.0)));
    }
    if (p.a0.x != 0.0) {
        c = expose(c, p.a0.x * 1.6);
        base = expose(vec3f(base), p.a0.x * 1.6).x;
        wide = expose(vec3f(wide), p.a0.x * 1.6).x;
    }
    // White balance in linear light, luminance held.
    if (p.a2.y != 0.0 || p.a2.z != 0.0) {
        let lin = to_lin(clamp(c, vec3f(0.0), vec3f(1.0)));
        let gain = vec3f(exp2(p.a2.y * 0.34 + p.a2.z * 0.10), exp2(p.a2.y * 0.03 - p.a2.z * 0.24), exp2(-p.a2.y * 0.52 + p.a2.z * 0.12));
        let w = lin * gain;
        c = to_srgb(w * (luma(lin) + 1e-4) / (luma(w) + 1e-4));
    }
    // Local tone on the edge-aware base, detail on top: no halos.
    let l0 = max(luma(c), 1e-4);
    let nb = tone_base(base);
    let detail = l0 - base;
    let mid = 1.0 - pow(abs(2.0 * base - 1.0), 2.5);
    let def = p.a3.x * 0.9 + p.a0.y * 0.22;
    let l1 = clamp(nb + detail * (1.0 + def * mid) + (base - wide) * def * 0.42 * mid, 0.0, 1.0);
    let ratio = l1 / l0;
    c = mix(vec3f(l1), c * ratio, clamp(1.0 - max(ratio - 1.6, 0.0) * 0.16, 0.55, 1.0));
    c = clamp(c, vec3f(0.0), vec3f(1.0));

    // Global tone.
    let bl = p.a1.z;
    if (bl > 0.0) { let k = bl * 0.16; c = max((c - k) / (1.0 - k), vec3f(0.0)); }
    else if (bl < 0.0) { let q = 1.0 - c; c += -bl * 0.13 * q * q * q; }
    if (p.a1.y != 0.0) { c = pow(c, vec3f(exp2(-p.a1.y * 0.85))); }
    let con = p.a1.x;
    if (con > 0.0) { c = mix(c, c * c * (3.0 - 2.0 * c), con * 0.85); }
    else if (con < 0.0) { c = mix(c, 0.46 + (c - 0.46) * 0.45, -con * 0.8); }

    let sat = p.a1.w; let vib = p.a2.x;
    if (sat != 0.0 || vib != 0.0) {
        var o = oklab(to_lin(c));
        let ch = length(o.yz);
        // Vibrance spares colours that are already strong, and skin.
        let hue = atan2(o.z, o.y);
        let skin = exp(-pow((hue - 0.95) / 0.45, 2.0)) * 0.55;
        var k = 1.0 + sat * select(1.0, 0.85, sat > 0.0);
        k *= 1.0 + vib * 0.9 * (1.0 - smoothstep(0.03, 0.22, ch)) * (1.0 - skin * step(0.0, vib));
        o = vec3f(o.x - max(k - 1.0, 0.0) * ch * 0.10, o.yz * max(k, 0.0));
        c = clamp(to_srgb(from_oklab(o)), vec3f(0.0), vec3f(1.0));
    }

    let ls = p.a3.w;
    if (ls > 0.0) {
        let n = f32(textureDimensions(look).x);
        let q = c * ((n - 1.0) / n) + 0.5 / n;
        c = mix(c, textureSampleLevel(look, smp, q, 0.0).rgb, ls);
    }
    if (p.fx.y > 0.0 || p.fx.z > 0.0) {
        let gl = textureSampleLevel(glow, smp, s, 0.0).rgb;
        let add = gl * vec3f(1.0, 0.36, 0.14) * p.fx.y * 0.55 + gl * p.fx.z * 0.5;
        c = 1.0 - (1.0 - c) * (1.0 - clamp(add, vec3f(0.0), vec3f(1.0)));
    }
    let vg = p.a3.z;
    if (vg != 0.0) {
        let q = (out_uv - 0.5) * 2.0;
        let r = pow(pow(abs(q.x), 2.4) + pow(abs(q.y), 2.4), 1.0 / 2.4);
        let v = smoothstep(0.35, 1.45, r) * vg;
        if (v > 0.0) { c = c * (1.0 - v * 0.95); } else { c = mix(c, vec3f(1.0), -v * 0.75); }
    }
    if (p.fx.x > 0.0) {
        // Grain in image space, so preview and export match; strongest in midtones.
        let q = s * vec2f(p.dim.x / p.dim.y, 1.0) * 760.0 + p.fx.w;
        let nse = vnoise(q) * 0.6 + vnoise(q * 2.13 + 17.0) * 0.4 - 0.5;
        let ly = luma(c);
        c += nse * p.fx.x * 0.26 * (0.35 + 0.65 * (1.0 - pow(abs(2.0 * ly - 1.0), 2.0)));
    }
    c = clamp(c, vec3f(0.0), vec3f(1.0));
    if (lit && (p.hdr.x > 0.0)) {
        let l = to_lin(c);
        let h = max((l + p.hdr.y) * exp2(up * p.hdr.x) - p.hdr.z, vec3f(0.0));
        if (p.hdr.w > 1.5) { return vec3f(clamp(log2((luma(h) + 0.015625) / (luma(l) + 0.015625)) / max(p.lens.z, 0.01), 0.0, 1.0)); }
        return to_srgb(h);
    }
    return c;
}

fn sd_rr(q0: vec2f, half: vec2f, r_in: f32) -> f32 {
    let r = min(r_in, min(half.x, half.y));
    let q = abs(q0) - half + r;
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2f(0.0))) - r;
}

@fragment
fn fs(i: VOut) -> @location(0) vec4f {
    let h = vec3f(i.uv, 1.0);
    let z = dot(p.h2.xyz, h);
    let s = vec2f(dot(p.h0.xyz, h), dot(p.h1.xyz, h)) / z;
    let dx = dpdx(s) * p.dim.xy; let dy = dpdy(s) * p.dim.xy;
    let lod = clamp(0.5 * log2(max(max(dot(dx, dx), dot(dy, dy)), 1e-6)), 0.0, 1.0);
    let ch = p.clip.zw * 0.5;
    var a = clamp(0.5 - sd_rr(i.world - p.clip.xy - ch, ch, p.viewport.w), 0.0, 1.0) * p.viewport.z;
    let e = (abs(s - 0.5) - 0.5) * p.dim.xy;
    let inside = clamp(0.5 - max(e.x, e.y), 0.0, 1.0);
    if (a <= 0.0 || (inside <= 0.0 && p.dim.z <= 0.0)) { discard; }
    var at = clamp(s, vec2f(0.0), vec2f(1.0));
    if (any(p.cam.xyz != vec3f(0.0))) { at = 1.0 - abs(1.0 - abs(parallax(at))); } // beyond the rim: mirrored
    let c = develop(at, i.uv, lod);
    let dither = (hash(i.pos.xy) - 0.5) / 255.0;
    a *= max(inside, p.dim.z);
    return vec4f(max((c + dither) * inside, vec3f(0.0)) * a, a);
}
