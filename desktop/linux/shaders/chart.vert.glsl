// Direct OpenGL 3.3 Core / Vulkan GLSL instanced shader for Kedge Linux (gtk4::GLArea).
// Renders ALL candles, studies, FRVP/TPO, text, trade lines, and DOM in ONE glDrawArraysInstanced call!
#version 330 core
layout(location = 0) in vec4 a_p0p1;      // x0, y0, x1, y1
layout(location = 1) in uint a_color;     // packed RGBA u32
layout(location = 2) in uint a_kind;      // 0 = rect, 1 = line
layout(location = 3) in float a_thick;

uniform vec2 u_viewport;
out vec4 v_color;

const vec2 kCorners[6] = vec2[6](
    vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 1.0),
    vec2(0.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0)
);

void main() {
    vec2 uv = kCorners[gl_VertexID];
    vec2 p0 = a_p0p1.xy;
    vec2 p1 = a_p0p1.zw;
    vec2 px;
    if (a_kind == 0u) {
        px = mix(p0, p1, uv);
    } else {
        vec2 d = p1 - p0;
        float len = max(length(d), 1e-4);
        vec2 n = vec2(-d.y, d.x) / len * (max(a_thick, 1.0) * 0.5);
        px = mix(p0, p1, uv.x) + n * (uv.y * 2.0 - 1.0);
    }
    vec2 ndc = vec2((px.x / max(u_viewport.x, 1.0)) * 2.0 - 1.0, 1.0 - (px.y / max(u_viewport.y, 1.0)) * 2.0);
    gl_Position = vec4(ndc, 0.0, 1.0);
    v_color = vec4(
        float(a_color & 0xFFu) / 255.0,
        float((a_color >> 8u) & 0xFFu) / 255.0,
        float((a_color >> 16u) & 0xFFu) / 255.0,
        float((a_color >> 24u) & 0xFFu) / 255.0
    );
}
