// Direct Apple Metal MSL instanced shader for Kedge macOS (MTKView / CAMetalLayer).
// Renders the entire 120Hz/240Hz ProMotion chart in ONE drawPrimitives(.triangle, vertexCount: 6, instanceCount: N)
// directly from Rust's 32-byte GpuQuad buffer — zero wgpu, zero CGImage copy, zero CPU readback!
#include <metal_stdlib>
using namespace metal;

struct ViewportUniforms {
    float2 viewport;
    float2 _pad;
};

struct GpuQuad {
    float2 p0;
    float2 p1;
    uint color_rgba;
    uint kind;
    float thickness;
    float _pad2;
};

struct VSOut {
    float4 pos [[position]];
    float4 color;
};

constant float2 kCorners[6] = {
    float2(0.0, 0.0), float2(1.0, 0.0), float2(1.0, 1.0),
    float2(0.0, 0.0), float2(1.0, 1.0), float2(0.0, 1.0)
};

static inline float4 unpack_rgba(uint c) {
    return float4(
        float(c & 0xFFu) / 255.0,
        float((c >> 8u) & 0xFFu) / 255.0,
        float((c >> 16u) & 0xFFu) / 255.0,
        float((c >> 24u) & 0xFFu) / 255.0
    );
}

vertex VSOut chart_vs(
    uint vid [[vertex_id]],
    uint iid [[instance_id]],
    constant ViewportUniforms &u [[buffer(0)]],
    const device GpuQuad *quads [[buffer(1)]]
) {
    GpuQuad q = quads[iid];
    float2 uv = kCorners[vid];
    float2 px;
    if (q.kind == 0u) {
        px = mix(q.p0, q.p1, uv);
    } else {
        float2 d = q.p1 - q.p0;
        float len = max(length(d), 1e-4);
        float2 n = float2(-d.y, d.x) / len * (max(q.thickness, 1.0) * 0.5);
        px = mix(q.p0, q.p1, uv.x) + n * (uv.y * 2.0 - 1.0);
    }
    float2 ndc = float2((px.x / max(u.viewport.x, 1.0)) * 2.0 - 1.0, 1.0 - (px.y / max(u.viewport.y, 1.0)) * 2.0);
    VSOut o;
    o.pos = float4(ndc, 0.0, 1.0);
    o.color = unpack_rgba(q.color_rgba);
    return o;
}

fragment float4 chart_fs(VSOut in [[stage_in]]) {
    return in.color;
}
