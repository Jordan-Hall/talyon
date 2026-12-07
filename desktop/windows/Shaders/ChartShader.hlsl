// Direct3D 11/12 native HLSL instanced shader for Kedge Windows (WinUI 3 SwapChainPanel).
// Renders ALL candles, studies, FRVP/TPO, text glyphs, trade lines, and DOM rows in ONE
// DrawInstanced(6, quadCount) call directly on the GPU — zero wgpu overhead, zero readback!

cbuffer ViewportCB : register(b0) {
    float2 u_viewport;
    float2 _pad;
};

struct GpuQuad {
    float2 p0;
    float2 p1;
    uint color_rgba;
    uint kind;       // 0 = filled rect, 1 = anti-aliased line segment
    float thickness;
    float _pad2;
};

StructuredBuffer<GpuQuad> g_quads : register(t0);

struct VSOut {
    float4 pos   : SV_Position;
    float4 color : COLOR0;
};

static const float2 kCorners[6] = {
    float2(0.0, 0.0), float2(1.0, 0.0), float2(1.0, 1.0),
    float2(0.0, 0.0), float2(1.0, 1.0), float2(0.0, 1.0)
};

float4 unpack_rgba(uint c) {
    return float4(
        float(c & 0xFFu) / 255.0,
        float((c >> 8u) & 0xFFu) / 255.0,
        float((c >> 16u) & 0xFFu) / 255.0,
        float((c >> 24u) & 0xFFu) / 255.0
    );
}

VSOut vs_main(uint vid : SV_VertexID, uint iid : SV_InstanceID) {
    GpuQuad q = g_quads[iid];
    float2 uv = kCorners[vid];
    float2 px;
    if (q.kind == 0u) {
        px = lerp(q.p0, q.p1, uv);
    } else {
        float2 d = q.p1 - q.p0;
        float len = max(length(d), 1e-4);
        float2 n = float2(-d.y, d.x) / len * (max(q.thickness, 1.0) * 0.5);
        px = lerp(q.p0, q.p1, uv.x) + n * (uv.y * 2.0 - 1.0);
    }
    float2 ndc = float2((px.x / max(u_viewport.x, 1.0)) * 2.0 - 1.0, 1.0 - (px.y / max(u_viewport.y, 1.0)) * 2.0);
    VSOut o;
    o.pos = float4(ndc, 0.0, 1.0);
    o.color = unpack_rgba(q.color_rgba);
    return o;
}

float4 ps_main(VSOut inp) : SV_Target {
    return inp.color;
}
