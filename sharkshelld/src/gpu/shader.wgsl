struct VIn {
    @location(0) pos: vec2<f32>,
    @location(1) pix: vec2<f32>,
    @location(2) rect: vec4<f32>,
    @location(3) params: vec4<f32>,
    @location(4) clip: vec4<f32>,
    @location(5) circle: vec4<f32>,
    @location(6) color: vec4<f32>,
    @location(7) uv: vec4<f32>,
    @location(8) clip_rr: vec4<f32>,
    @location(9) extra: vec4<f32>,
    @location(10) uv2: vec4<f32>,
};

struct VOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) pix: vec2<f32>,
    @location(1) rect: vec4<f32>,
    @location(2) params: vec4<f32>,
    @location(3) clip: vec4<f32>,
    @location(4) circle: vec4<f32>,
    @location(5) color: vec4<f32>,
    @location(6) uv: vec4<f32>,
    @location(7) clip_rr: vec4<f32>,
    @location(8) extra: vec4<f32>,
    @location(9) uv2: vec4<f32>,
};

@group(0) @binding(0) var atlas_tex: texture_2d<f32>;
@group(0) @binding(1) var atlas_samp: sampler;

fn liquid_layer_coords(p: vec2<f32>, viewport: vec2<f32>, cosines: vec3<f32>, sines: vec3<f32>) -> array<vec2<f32>, 3> {
    let d = max(viewport.x, viewport.y) * 1.3;
    let pivot = vec2<f32>(d * 0.5, d * 0.5);
    let offset = (viewport - vec2<f32>(d, d)) * 0.5;
    let a = liquid_unrotate(p - offset - pivot, cosines.x, sines.x) + pivot;
    let b = liquid_unrotate(p - offset + viewport * vec2<f32>(0.95, 0.7) - pivot, cosines.y, sines.y) + pivot;
    let q = liquid_unrotate(p - viewport * 0.5, cosines.z, sines.z) + viewport * 0.5;
    let c = liquid_unrotate(q - offset + viewport * vec2<f32>(0.5, -0.7) - pivot, cosines.z, sines.z) + pivot;
    return array<vec2<f32>, 3>(a, b, c);
}

@vertex
fn vs_main(in: VIn) -> VOut {
    var out: VOut;
    out.clip_pos = vec4<f32>(in.pos, 0.0, 1.0);
    out.pix = in.pix;
    out.rect = in.rect;
    out.params = in.params;
    out.clip = in.clip;
    out.circle = in.circle;
    out.color = in.color;
    out.uv = in.uv;
    out.clip_rr = in.clip_rr;
    out.extra = in.extra;
    out.uv2 = in.uv2;
    if (i32(in.params.x + 0.5) == 8) {
        let viewport = in.rect.xy;
        var p = (in.pix / max(in.rect.zw, vec2<f32>(1.0, 1.0))) * viewport;
        p = (p - viewport * 0.5) / 1.3 + viewport * 0.5;
        let coords = liquid_layer_coords(p, viewport, in.circle.xyz, in.extra.xyz);
        let d = max(viewport.x, viewport.y) * 1.3;
        out.clip = vec4<f32>(coords[0], coords[1]);
        out.circle = vec4<f32>(coords[2], 0.0, 0.0);
        out.extra = vec4<f32>(
            1.0 / max(in.clip.x, 0.0001),
            1.0 / max(in.clip.y, 0.0001),
            128.0 / (224.0 * d),
            0.0,
        );
    }
    return out;
}

fn sd_box(p: vec2<f32>, center: vec2<f32>, half: vec2<f32>) -> f32 {
    let d = abs(p - center) - half;
    return length(max(d, vec2<f32>(0.0, 0.0))) + min(max(d.x, d.y), 0.0);
}

fn sd_rrect(p: vec2<f32>, center: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    let rr = min(r, min(half.x, half.y));
    let q = abs(p - center) - half + vec2<f32>(rr, rr);
    return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - rr;
}

fn sd_segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let denom = max(dot(ba, ba), 0.000001);
    let h = clamp(dot(pa, ba) / denom, 0.0, 1.0);
    return length(pa - ba * h);
}

fn sd_segment_square(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, half: f32) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let len = length(ba);
    if (len < 0.0001) {
        return length(pa) - half;
    }
    let dir = ba / len;
    let along = dot(pa, dir);
    let across = abs(pa.x * dir.y - pa.y * dir.x);
    let qx = abs(along - len * 0.5) - (len * 0.5 + half);
    let qy = across - half;
    return length(max(vec2<f32>(qx, qy), vec2<f32>(0.0))) + min(max(qx, qy), 0.0);
}


fn liquid_unrotate(p: vec2<f32>, c: f32, s: f32) -> vec2<f32> {
    return vec2<f32>(c * p.x + s * p.y, -s * p.x + c * p.y);
}

fn liquid_over(a: vec4<f32>, b: vec4<f32>) -> vec4<f32> {
    return a + b * (1.0 - a.a);
}

fn liquid_sample_uv(p: vec2<f32>, old: bool, active_uv: vec4<f32>, prev_uv: vec4<f32>) -> vec4<f32> {
    let rect = select(active_uv, prev_uv, old);
    return textureSampleLevel(atlas_tex, atlas_samp, mix(rect.xy, rect.zw, p), 0.0);
}

fn liquid_layers(
    p0: vec2<f32>,
    p1: vec2<f32>,
    p2: vec2<f32>,
    old: bool,
    alpha: f32,
    active_uv: vec4<f32>,
    prev_uv: vec4<f32>,
) -> vec4<f32> {
    if (alpha <= 0.0) {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    let first = liquid_sample_uv(p0, old, active_uv, prev_uv) * alpha;
    let second = liquid_sample_uv(p1, old, active_uv, prev_uv) * alpha;
    let third = liquid_sample_uv(p2, old, active_uv, prev_uv) * alpha;
    return third + (second + first * (1.0 - second.a)) * (1.0 - third.a);
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
    let kind = i32(in.params.x + 0.5);
    var out_color = vec4<f32>(0.0, 0.0, 0.0, 0.0);
    if (kind == 0) {
        let c = in.rect.xy + in.rect.zw * 0.5;
        let h = in.rect.zw * 0.5;
        let d = sd_box(in.pix, c, h);
        let cov = clamp(0.5 - d, 0.0, 1.0);
        let a = in.color.a * cov;
        out_color = vec4<f32>(in.color.rgb * a, a);
    } else if (kind == 1) {
        let c = in.rect.xy + in.rect.zw * 0.5;
        let h = in.rect.zw * 0.5;
        let d = sd_rrect(in.pix, c, h, in.params.y);
        let cov = clamp(0.5 - d, 0.0, 1.0);
        let a = in.color.a * cov;
        out_color = vec4<f32>(in.color.rgb * a, a);
    } else if (kind == 2) {
        let inset = in.params.z * 0.5;
        let c = in.rect.xy + in.rect.zw * 0.5;
        let h = max(in.rect.zw * 0.5 - vec2<f32>(inset, inset), vec2<f32>(0.0, 0.0));
        let r = max(in.params.y - inset, 0.0);
        let d = abs(sd_rrect(in.pix, c, h, r)) - inset;
        let cov = clamp(0.5 - d, 0.0, 1.0);
        let a = in.color.a * cov;
        out_color = vec4<f32>(in.color.rgb * a, a);
    } else if (kind == 3) {
        let c = in.rect.xy + in.rect.zw * 0.5;
        let h = in.rect.zw * 0.5;
        let d_clip = sd_rrect(in.pix, c, h, in.params.y);
        let d_circle = length(in.pix - in.circle.xy) - in.circle.z;
        let d = max(d_clip, d_circle);
        let cov = clamp(0.5 - d, 0.0, 1.0);
        let a = in.color.a * cov;
        out_color = vec4<f32>(in.color.rgb * a, a);
    } else if (kind == 4) {
        let local = (in.pix - in.rect.xy) / in.rect.zw;
        let uv = mix(in.uv.xy, in.uv.zw, local);
        let dims = vec2<f32>(f32(textureDimensions(atlas_tex).x), f32(textureDimensions(atlas_tex).y));
        let coord = vec2<i32>(floor(uv * dims));
        let t = textureLoad(atlas_tex, coord, 0);
        let a = in.color.a * t.r;
        out_color = vec4<f32>(in.color.rgb * a, a);
    } else if (kind == 5) {
        let local = (in.pix - in.rect.xy) / in.rect.zw;
        let uv = mix(in.uv.xy, in.uv.zw, local);
        let dims = vec2<f32>(f32(textureDimensions(atlas_tex).x), f32(textureDimensions(atlas_tex).y));
        let coord = vec2<i32>(floor(uv * dims));
        let t = textureLoad(atlas_tex, coord, 0);
        out_color = t * in.color.a;
    } else if (kind == 6) {
        let local = (in.pix - in.rect.xy) / in.rect.zw;
        let uv = mix(in.uv.xy, in.uv.zw, local);
        let t = textureSampleLevel(atlas_tex, atlas_samp, uv, 0.0);
        out_color = t * in.color.a;
    } else if (kind == 8) {
        let bias = vec2<f32>(48.0 / 224.0, 48.0 / 224.0);
        let scale = vec2<f32>(in.extra.x * in.extra.z, in.extra.z);
        let p0 = clamp(in.clip.xy * scale + bias, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
        let p1 = clamp(in.clip.zw * scale + bias, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
        let p2 = clamp(in.circle.xy * scale + bias, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
        let crossfade = in.params.y;
        var color = liquid_layers(p0, p1, p2, false, crossfade, in.uv, in.uv2);
        if (crossfade < 1.0) {
            let old_scale = vec2<f32>(in.extra.y * in.extra.z, in.extra.z);
            let q0 = clamp(in.clip.xy * old_scale + bias, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
            let q1 = clamp(in.clip.zw * old_scale + bias, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
            let q2 = clamp(in.circle.xy * old_scale + bias, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
            color = liquid_over(color, liquid_layers(q0, q1, q2, true, 1.0 - crossfade, in.uv, in.uv2));
        }
        color = liquid_over(vec4<f32>(0.0, 0.0, 0.0, 128.0 / 255.0), color);
        let tint = 13.0 / 255.0;
        color = liquid_over(vec4<f32>(tint, tint, tint, tint), color);
        color = liquid_over(color, vec4<f32>(in.color.rgb, 1.0));
        if (in.params.z > 0.5) {
            color = liquid_over(vec4<f32>(1.0, 1.0, 1.0, 0.6), color);
        }
        out_color = vec4<f32>(color.rgb, 1.0);
    } else {
        var d: f32;
        if (in.params.z > 0.5) {
            d = sd_segment(in.pix, in.clip.xy, in.clip.zw) - in.params.y;
        } else {
            d = sd_segment_square(in.pix, in.clip.xy, in.clip.zw, in.params.y);
        }
        let cov = clamp(0.5 - d, 0.0, 1.0);
        let a = in.color.a * cov;
        out_color = vec4<f32>(in.color.rgb * a, a);
    }
    if (in.params.w > 0.0 && in.clip_rr.z > 0.0 && in.clip_rr.w > 0.0) {
        let c = in.clip_rr.xy + in.clip_rr.zw * 0.5;
        let h = in.clip_rr.zw * 0.5;
        let d = sd_rrect(in.pix, c, h, in.params.w);
        let cov = clamp(0.5 - d, 0.0, 1.0);
        out_color = out_color * cov;
    }
    return out_color;
}
