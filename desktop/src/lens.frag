#version 440
// Liquid glass: refracts `source` through a clear slab with a thick curved rim.
// lens/lens.cpp carries the same optics for KWin; change both together.
layout(location = 0) in vec2 qt_TexCoord0;
layout(location = 0) out vec4 fragColor;
layout(std140, binding = 0) uniform buf {
    mat4 qt_Matrix;
    float qt_Opacity;
    float radius;      // corner radius, px
    float rim;         // width of the curved edge, px
    float pad;         // extra backdrop captured around the item, px
    vec2 size;         // item size, px
    float shade;       // 0 clear, 1 dims bright backdrops under text
    float frost;       // blur level in the middle, 0 for clear glass
};
layout(binding = 1) uniform sampler2D source;
float lod = 0.0;
vec3 backdrop(vec2 p) {
    vec2 t = (p + size * 0.5 + pad) / (size + 2.0 * pad);
    vec2 o = lod < 0.05 ? vec2(0.0) : exp2(lod) * 0.75 / (size + 2.0 * pad);     // four taps hide the mip level's blocks
    return 0.25 * (texture(source, t + o, lod) + texture(source, t - o, lod) + texture(source, t + vec2(o.x, -o.y), lod) + texture(source, t + vec2(-o.x, o.y), lod)).rgb;
}
//OPTICS
void main() {
    vec2 p = (qt_TexCoord0 - 0.5) * size;
    lod = frost * smoothstep(0.0, rim, -box(p, size * 0.5, min(radius, min(size.x, size.y) * 0.5)));
    fragColor = glass(p, size * 0.5, radius, rim, shade) * qt_Opacity;
}
