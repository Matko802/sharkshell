#version 440
layout(location = 0) in vec2 qt_TexCoord0;
layout(location = 0) out vec4 fragColor;
layout(std140, binding = 0) uniform buf {
    mat4 qt_Matrix;
    float qt_Opacity;
    vec2 viewport;
    vec2 ratios;
    vec3 cosines;
    vec3 sines;
    float crossfade;
    vec4 backgroundColor;
    float lightMode;
};
layout(binding = 1) uniform sampler2D artwork;
layout(binding = 2) uniform sampler2D previous;

vec2 unrotate(vec2 p, float c, float s) {
    return vec2(c * p.x + s * p.y, -s * p.x + c * p.y);
}

vec4 over(vec4 a, vec4 b) {
    return a + b * (1.0 - a.a);
}

vec4 sampleArt(vec2 uv, float old) {
    vec2 p = clamp((uv * 128.0 + 48.0) / 224.0, vec2(0.0), vec2(1.0));
    return old > 0.5 ? texture(previous, p) : texture(artwork, p);
}

vec4 layers(vec2 p, float ratio, float old, float alpha) {
    if (alpha <= 0.0)
        return vec4(0.0);
    float d = max(viewport.x, viewport.y) * 1.3;
    vec2 pivot = vec2(d * 0.5);
    vec2 offset = (viewport - vec2(d)) * 0.5;
    vec2 dimensions = vec2(d * ratio, d);
    vec2 a = (unrotate(p - offset - pivot, cosines.x, sines.x) + pivot) / dimensions;
    vec2 b = (unrotate(p - offset + viewport * vec2(0.95, 0.7) - pivot, cosines.y, sines.y) + pivot) / dimensions;
    vec2 q = unrotate(p - viewport * 0.5, cosines.z, sines.z) + viewport * 0.5;
    vec2 c = (unrotate(q - offset + viewport * vec2(0.5, -0.7) - pivot, cosines.z, sines.z) + pivot) / dimensions;
    vec4 first = sampleArt(a, old) * alpha;
    vec4 second = sampleArt(b, old) * alpha;
    vec4 third = sampleArt(c, old) * alpha;
    return third + (second + first * (1.0 - second.a)) * (1.0 - third.a);
}

void main() {
    vec2 p = qt_TexCoord0 * viewport;
    p = (p - viewport * 0.5) / 1.3 + viewport * 0.5;
    vec4 color = layers(p, ratios.x, 0.0, crossfade);
    if (crossfade < 1.0)
        color = over(color, layers(p, ratios.y, 1.0, 1.0 - crossfade));
    color = over(vec4(0.0, 0.0, 0.0, 128.0 / 255.0), color);
    color = over(vec4(13.0 / 255.0), color);
    color = over(color, vec4(backgroundColor.rgb, 1.0));
    if (lightMode > 0.5)
        color = over(vec4(1.0, 1.0, 1.0, 0.6), color);
    fragColor = vec4(color.rgb * qt_Opacity, 1.0);
}
