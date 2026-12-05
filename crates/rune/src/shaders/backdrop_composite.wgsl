// Draws a blurred backdrop (`backdrop_blur.wgsl`'s half-resolution result) inside a backdrop
// blur record's rounded rect, less its hole (`El::backdrop_blur_hole`: the rounded rect `uv`
// with corner radii `border`, when it has a size), cut by its clip, at its opacity (`fill.a`),
// through its linear masks down and across (`El::backdrop_blur_mask`, packed in `params.z`:
// four 6-bit positions; 0 for none). Group 0 is the uber
// shader's, so the record lands in whichever target (frame or isolated layer) is being drawn.
// Prepended with `clip.wgsl`.

struct Globals {
    viewport: vec2<f32>,
    pad: vec2<f32>,
    flags: vec4<f32>,
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(3) var<uniform> projection: vec4<f32>;
@group(1) @binding(0) var blurred: texture_2d<f32>;
@group(1) @binding(1) var smp: sampler;

struct Level {
    w: vec4<f32>,
    region: vec4<f32>,
    map: vec4<f32>,
    // The pyramid's window origin xy and extent zw, in device pixels.
    place: vec4<f32>,
};
@group(1) @binding(2) var<uniform> u: Level;

struct In {
    @builtin(vertex_index) vi: u32,
    @location(0) rect: vec4<f32>,
    @location(1) radii: vec4<f32>,
    @location(2) fill: vec4<f32>,
    @location(3) hole_radii: vec4<f32>,
    @location(4) params: vec4<f32>,
    @location(5) hole: vec4<f32>,
    @location(6) clip: vec4<f32>,
    @location(7) fade: vec4<u32>,
};

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) rect: vec4<f32>,
    @location(1) @interpolate(flat) radii: vec4<f32>,
    @location(2) @interpolate(flat) alpha: f32,
    @location(3) @interpolate(flat) clip: vec4<f32>,
    @location(4) @interpolate(flat) fade: vec4<u32>,
    @location(5) @interpolate(flat) hole: vec4<f32>,
    @location(6) @interpolate(flat) hole_radii: vec4<f32>,
    @location(7) @interpolate(flat) mask: u32,
};

@vertex
fn vs(i: In) -> Out {
    let corner = vec2<f32>(f32(i.vi & 1u), f32(i.vi >> 1u));
    let p = i.rect.xy - vec2<f32>(1.0) + corner * (i.rect.zw + vec2<f32>(2.0));
    let size_px = select(g.viewport, projection.zw, projection.z > 0.0);
    let local = p - projection.xy;
    var o: Out;
    o.pos = vec4<f32>(local.x / size_px.x * 2.0 - 1.0, 1.0 - local.y / size_px.y * 2.0, 0.0, 1.0);
    o.rect = i.rect;
    o.radii = i.radii;
    o.alpha = i.fill.a;
    o.clip = i.clip;
    o.fade = i.fade;
    o.hole = i.hole;
    o.hole_radii = i.hole_radii;
    o.mask = u32(round(i.params.z));
    return o;
}

// One axis' share of the blur at `t` from its 12 packed bits (`backdrop_blur::ramp`).
fn mask_ramp(bits: u32, t: f32) -> f32 {
    let clear = f32((bits >> 6u) & 63u) / 63.0;
    let full = f32(bits & 63u) / 63.0;
    if (clear == full) { return 1.0; }
    return clamp((t - clear) / (full - clear), 0.0, 1.0);
}

@fragment
fn fs(i: Out) -> @location(0) vec4<f32> {
    // Fragment position is the rasterizer's exact pixel centre; interpolated quad coordinates
    // drift by subpixel ULPs on D3D12, leaving top/left edge coverage below 1.0 in Rgba16Float
    // layers and shifting blur pyramid sample UVs.
    let screen = i.pos.xy + projection.xy;
    let half = i.rect.zw * 0.5;
    let d = sd_rounded(screen - (i.rect.xy + half), half, i.radii);
    var cov = clamp(0.5 - d, 0.0, 1.0) * clip_alpha_stops(screen, i.clip, i.fade, g.flags.zw) * i.alpha;
    if (i.hole.z > 0.0 && i.hole.w > 0.0) {
        let hh = i.hole.zw * 0.5;
        let dh = sd_rounded(screen - (i.hole.xy + hh), hh, i.hole_radii);
        cov = cov * (1.0 - clamp(0.5 - dh, 0.0, 1.0));
    }
    if (i.mask != 0u) {
        let down = (screen.y - i.rect.y) / max(i.rect.w, 1e-6);
        let across = (screen.x - i.rect.x) / max(i.rect.z, 1e-6);
        cov = cov * mask_ramp(i.mask >> 12u, down) * mask_ramp(i.mask & 4095u, across);
    }
    let col = textureSampleLevel(blurred, smp, (screen - u.place.xy) / u.place.zw, 0.0);
    return col * cov;
}
