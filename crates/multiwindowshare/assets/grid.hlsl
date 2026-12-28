struct VSOut { float4 pos : SV_POSITION; float2 uv : TEXCOORD0; };

VSOut VS(uint id : SV_VertexID)
{
    VSOut output;
    float2 uv = float2((id << 1) & 2, id & 2);
    output.uv = uv;
    output.pos = float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    return output;
}

cbuffer TileColor : register(b0)
{
    float is_hdr;
    float sdr_white_scale;
    float peak_ratio;
    float _pad;
};

Texture2D srcTexture : register(t0);
SamplerState srcSampler : register(s0);

float4 PS(VSOut input) : SV_TARGET
{
    float4 sample_color = srcTexture.Sample(srcSampler, input.uv);
    if (is_hdr < 0.5)
    {
        return sample_color;
    }

    float3 lin = max(sample_color.rgb * sdr_white_scale, float3(0.0, 0.0, 0.0));
    float luma = dot(lin, float3(0.2126, 0.7152, 0.0722));
    float3 mapped = float3(0.0, 0.0, 0.0);
    if (luma > 1.0e-6)
    {
        float peak_sq = max(peak_ratio * peak_ratio, 1.5625);
        float mapped_luma = (luma * (1.0 + luma / peak_sq)) / (1.0 + luma);
        mapped = lin * (mapped_luma / luma);
    }

    float3 clamped = saturate(mapped);
    float3 srgb_low = clamped * 12.92;
    float3 srgb_high = 1.055 * pow(max(clamped, float3(0.0031308, 0.0031308, 0.0031308)), 1.0 / 2.4) - 0.055;
    float3 srgb = lerp(srgb_high, srgb_low, step(clamped, float3(0.0031308, 0.0031308, 0.0031308)));
    return float4(srgb, 1.0);
}
