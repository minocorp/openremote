struct Present {
    float4 red;
    float4 green;
    float4 blue;
    float4 footprint;
};

struct Varyings {
    float4 position : SV_Position;
    float2 uv : LOC0;
};

Texture2D<float4> luma : register(t0);
Texture2D<float4> chroma : register(t1);
Texture2D<float4> overlay : register(t2);
SamplerState nagaSamplerHeap[2048]: register(s0, space0);
SamplerComparisonState nagaComparisonSamplerHeap[2048]: register(s0, space1);
StructuredBuffer<uint> nagaGroup0SamplerIndexArray : register(t3, space0);
static const SamplerState linear_clamp = nagaSamplerHeap[nagaGroup0SamplerIndexArray[0]];
cbuffer present : register(b0) { Present present; }

struct VertexOutput_present_vertex {
    float2 uv_2 : LOC0;
    float4 position : SV_Position;
};

struct FragmentInput_present_fragment {
    float2 uv_3 : LOC0;
    float4 position_1 : SV_Position;
};

float3 video(float2 uv)
{
    float4 _e4 = luma.SampleLevel(linear_clamp, uv, 0.0);
    float y = _e4.x;
    float4 _e9 = chroma.SampleLevel(linear_clamp, uv, 0.0);
    float2 cbcr = _e9.xy;
    float4 ycbcr = float4(y, cbcr, 1.0);
    float4 _e15 = present.red;
    float4 _e19 = present.green;
    float4 _e23 = present.blue;
    return float3(dot(_e15, ycbcr), dot(_e19, ycbcr), dot(_e23, ycbcr));
}

float3 composed(float2 uv_1)
{
    float4 refined = overlay.SampleLevel(linear_clamp, uv_1, 0.0);
    const float3 _e5 = video(uv_1);
    return lerp(_e5, refined.xyz, refined.w);
}

VertexOutput_present_vertex present_vertex(uint index : SV_VertexID)
{
    Varyings out_ = (Varyings)0;

    float2 corner = float2(float(((index << 1u) & 2u)), float((index & 2u)));
    out_.position = float4(((corner.x * 2.0) - 1.0), (1.0 - (corner.y * 2.0)), 0.0, 1.0);
    out_.uv = corner;
    Varyings _e26 = out_;
    const Varyings varyings = _e26;
    const VertexOutput_present_vertex varyings_1 = { varyings.uv, varyings.position };
    return varyings_1;
}

float4 present_fragment(FragmentInput_present_fragment fragmentinput_present_fragment) : SV_Target0
{
    Varyings in_ = { float4(fragmentinput_present_fragment.position_1.xyz, 1.0 / fragmentinput_present_fragment.position_1.w), fragmentinput_present_fragment.uv_3 };
    float4 _e3 = present.footprint;
    if (all((_e3.xy == (0.0).xx))) {
        const float3 _e10 = composed(in_.uv);
        return float4(clamp(_e10, (0.0).xxx, (1.0).xxx), 1.0);
    }
    float4 _e20 = present.footprint;
    float2 quarter = (_e20.xy * 0.25);
    const float3 _e31 = composed((in_.uv + float2(-(quarter.x), -(quarter.y))));
    const float3 _e38 = composed((in_.uv + float2(quarter.x, -(quarter.y))));
    const float3 _e46 = composed((in_.uv + float2(-(quarter.x), quarter.y)));
    const float3 _e53 = composed((in_.uv + float2(quarter.x, quarter.y)));
    float3 sum = (((_e31 + _e38) + _e46) + _e53);
    return float4(clamp((sum * 0.25), (0.0).xxx, (1.0).xxx), 1.0);
}
