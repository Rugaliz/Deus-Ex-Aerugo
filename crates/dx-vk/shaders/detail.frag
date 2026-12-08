#version 450
// D3DDrv's detail texture pass (DrawComplexSurface 10003900): stage 0 BLENDDIFFUSEALPHA, the detail texel over the
// vertex colour (grey 0x80) by the vertex alpha (`v_color.r`, the near fade), drawn modulated (DESTCOLOR, SRCCOLOR).
layout(push_constant) uniform Push {
    mat4 vp;
    uvec4 params;
} pc;
layout(set = 0, binding = 0) uniform sampler2D tex;
layout(location = 0) in vec2 v_uv;
layout(location = 1) in vec3 v_color;
// the mesh vertex shader's other outputs (unused here)
layout(location = 2) in vec3 v_fog;
layout(location = 3) in vec3 v_pos;
layout(location = 4) in vec3 v_normal;
layout(location = 5) flat in uint v_light;
layout(location = 0) out vec4 out_color;
void main() {
    vec3 t = texture(tex, v_uv).rgb;
    float a = v_color.r;
    // the improved picture: the fade from this pixel's own depth (v_color.g, interpolated exactly: it is linear on the
    // polygon) and the layer's NearZ (v_color.b), with the original's formula min(255, round(100 (NearZ / z - 1)))
    if (pc.params.x == 1u && v_color.g > 0.0) {
        a = clamp(round(100.0 * (v_color.b / v_color.g - 1.0)), 0.0, 255.0) / 255.0;
    }
    out_color = vec4(t * a + vec3(128.0 / 255.0) * (1.0 - a), 1.0);
}
