struct VSOut { float4 pos : SV_POSITION; float2 uv : TEXCOORD0; };

VSOut VS(uint id : SV_VertexID)
{
    VSOut output;
    float2 uv = float2((id << 1) & 2, id & 2);
    output.uv = uv;
    output.pos = float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    return output;
}

Texture2D srcTexture : register(t0);
SamplerState srcSampler : register(s0);

float4 PS(VSOut input) : SV_TARGET
{
    return srcTexture.Sample(srcSampler, input.uv);
}
