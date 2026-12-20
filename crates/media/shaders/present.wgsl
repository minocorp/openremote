struct Present {
    red: vec4<f32>,
    green: vec4<f32>,
    blue: vec4<f32>,
    footprint: vec4<f32>,
}

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@group(0) @binding(0) var luma: texture_2d<f32>;
@group(0) @binding(1) var chroma: texture_2d<f32>;
@group(0) @binding(2) var overlay: texture_2d<f32>;
@group(0) @binding(3) var linear_clamp: sampler;
@group(0) @binding(4) var<uniform> present: Present;

@vertex
fn present_vertex(@builtin(vertex_index) index: u32) -> Varyings {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    var out: Varyings;
    out.position = vec4<f32>(corner.x * 2.0 - 1.0, 1.0 - corner.y * 2.0, 0.0, 1.0);
    out.uv = corner;
    return out;
}

fn video(uv: vec2<f32>) -> vec3<f32> {
    let y = textureSampleLevel(luma, linear_clamp, uv, 0.0).r;
    let cbcr = textureSampleLevel(chroma, linear_clamp, uv, 0.0).rg;
    let ycbcr = vec4<f32>(y, cbcr, 1.0);
    return vec3<f32>(dot(present.red, ycbcr), dot(present.green, ycbcr), dot(present.blue, ycbcr));
}

fn composed(uv: vec2<f32>) -> vec3<f32> {
    let refined = textureSampleLevel(overlay, linear_clamp, uv, 0.0);
    return mix(video(uv), refined.rgb, refined.a);
}

@fragment
fn present_fragment(in: Varyings) -> @location(0) vec4<f32> {
    if (all(present.footprint.xy == vec2<f32>(0.0))) {
        return vec4<f32>(clamp(composed(in.uv), vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    }
    let quarter = present.footprint.xy * 0.25;
    let sum = composed(in.uv + vec2<f32>(-quarter.x, -quarter.y))
        + composed(in.uv + vec2<f32>(quarter.x, -quarter.y))
        + composed(in.uv + vec2<f32>(-quarter.x, quarter.y))
        + composed(in.uv + vec2<f32>(quarter.x, quarter.y));
    return vec4<f32>(clamp(sum * 0.25, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
