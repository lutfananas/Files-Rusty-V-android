// ----------------------------------------------------------------- blur chain
struct BOut { @builtin(position) pos: vec4f, @location(0) uv: vec2f };
@vertex
fn blit_vs(@builtin(vertex_index) vi: u32) -> BOut {
    var o: BOut;
    let c = vec2f(f32((vi << 1u) & 2u), f32(vi & 2u));
    o.pos = vec4f(c.x * 2.0 - 1.0, 1.0 - c.y * 2.0, 0.0, 1.0);
    o.uv = c;
    return o;
}
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var src_smp: sampler;

@fragment
fn blit_fs(i: BOut) -> @location(0) vec4f { return textureSampleLevel(src, src_smp, i.uv, 0.0); }

// Wide 13-tap downsample; stays stable while content scrolls underneath.
@fragment
fn down_fs(i: BOut) -> @location(0) vec4f {
    let t = 1.0 / vec2f(textureDimensions(src));
    var c = textureSampleLevel(src, src_smp, i.uv, 0.0) * 0.125;
    for (var k = 0; k < 4; k++) {
        let o = vec2f(f32(k & 1) * 2.0 - 1.0, f32(k >> 1) * 2.0 - 1.0);
        c += textureSampleLevel(src, src_smp, i.uv + o * t, 0.0) * 0.125;
        c += textureSampleLevel(src, src_smp, i.uv + o * t * 2.0, 0.0) * 0.03125;
    }
    c += textureSampleLevel(src, src_smp, i.uv + vec2f(2.0, 0.0) * t, 0.0) * 0.0625;
    c += textureSampleLevel(src, src_smp, i.uv - vec2f(2.0, 0.0) * t, 0.0) * 0.0625;
    c += textureSampleLevel(src, src_smp, i.uv + vec2f(0.0, 2.0) * t, 0.0) * 0.0625;
    c += textureSampleLevel(src, src_smp, i.uv - vec2f(0.0, 2.0) * t, 0.0) * 0.0625;
    return c;
}
