// language: metal2.1
#include <metal_stdlib>
#include <simd/simd.h>

using metal::uint;

struct Present {
    metal::float4 red;
    metal::float4 green;
    metal::float4 blue;
    metal::float4 footprint;
};
struct Varyings {
    metal::float4 position;
    metal::float2 uv;
    char _pad2[8];
};

metal::float3 video(
    metal::float2 uv,
    metal::texture2d<float, metal::access::sample> luma,
    metal::texture2d<float, metal::access::sample> chroma,
    metal::sampler linear_clamp,
    constant Present& present
) {
    metal::float4 _e4 = luma.sample(linear_clamp, uv, metal::level(0.0));
    float y = _e4.x;
    metal::float4 _e9 = chroma.sample(linear_clamp, uv, metal::level(0.0));
    metal::float2 cbcr = _e9.xy;
    metal::float4 ycbcr = metal::float4(y, cbcr, 1.0);
    metal::float4 _e15 = present.red;
    metal::float4 _e19 = present.green;
    metal::float4 _e23 = present.blue;
    return metal::float3(metal::dot(_e15, ycbcr), metal::dot(_e19, ycbcr), metal::dot(_e23, ycbcr));
}

metal::float3 composed(
    metal::float2 uv_1,
    metal::texture2d<float, metal::access::sample> luma,
    metal::texture2d<float, metal::access::sample> chroma,
    metal::texture2d<float, metal::access::sample> overlay,
    metal::sampler linear_clamp,
    constant Present& present
) {
    metal::float4 refined = overlay.sample(linear_clamp, uv_1, metal::level(0.0));
    metal::float3 _e5 = video(uv_1, luma, chroma, linear_clamp, present);
    return metal::mix(_e5, refined.xyz, refined.w);
}

struct present_vertexInput {
};
struct present_vertexOutput {
    metal::float4 position [[position]];
    metal::float2 uv [[user(loc0), center_perspective]];
};
vertex present_vertexOutput present_vertex(
  uint index [[vertex_id]]
) {
    Varyings out = {};
    metal::float2 corner = metal::float2(static_cast<float>((index << 1u) & 2u), static_cast<float>(index & 2u));
    out.position = metal::float4((corner.x * 2.0) - 1.0, 1.0 - (corner.y * 2.0), 0.0, 1.0);
    out.uv = corner;
    Varyings _e26 = out;
    const auto _tmp = _e26;
    return present_vertexOutput { _tmp.position, _tmp.uv };
}


struct present_fragmentInput {
    metal::float2 uv_2 [[user(loc0), center_perspective]];
};
struct present_fragmentOutput {
    metal::float4 member_1 [[color(0)]];
};
fragment present_fragmentOutput present_fragment(
  present_fragmentInput varyings_1 [[stage_in]]
, metal::float4 position [[position]]
, metal::texture2d<float, metal::access::sample> luma [[texture(0)]]
, metal::texture2d<float, metal::access::sample> chroma [[texture(1)]]
, metal::texture2d<float, metal::access::sample> overlay [[texture(2)]]
, metal::sampler linear_clamp [[sampler(0)]]
, constant Present& present [[buffer(0)]]
) {
    const Varyings in = { position, varyings_1.uv_2 };
    metal::float4 _e3 = present.footprint;
    if (metal::all(_e3.xy == metal::float2(0.0))) {
        metal::float3 _e10 = composed(in.uv, luma, chroma, overlay, linear_clamp, present);
        return present_fragmentOutput { metal::float4(metal::clamp(_e10, metal::float3(0.0), metal::float3(1.0)), 1.0) };
    }
    metal::float4 _e20 = present.footprint;
    metal::float2 quarter = _e20.xy * 0.25;
    metal::float3 _e31 = composed(in.uv + metal::float2(-(quarter.x), -(quarter.y)), luma, chroma, overlay, linear_clamp, present);
    metal::float3 _e38 = composed(in.uv + metal::float2(quarter.x, -(quarter.y)), luma, chroma, overlay, linear_clamp, present);
    metal::float3 _e46 = composed(in.uv + metal::float2(-(quarter.x), quarter.y), luma, chroma, overlay, linear_clamp, present);
    metal::float3 _e53 = composed(in.uv + metal::float2(quarter.x, quarter.y), luma, chroma, overlay, linear_clamp, present);
    metal::float3 sum = ((_e31 + _e38) + _e46) + _e53;
    return present_fragmentOutput { metal::float4(metal::clamp(sum * 0.25, metal::float3(0.0), metal::float3(1.0)), 1.0) };
}
