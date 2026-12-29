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
};

@group(0) @binding(0) var atlas_tex: texture_2d<f32>;
@group(0) @binding(1) var atlas_samp: sampler;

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
