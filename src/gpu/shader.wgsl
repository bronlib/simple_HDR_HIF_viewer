struct Params {
    // 0 = sRGB SDR, 1 = extended linear scRGB, 2 = HDR10 PQ, 3 = HLG,
    // 4 = encoded extended-range sRGB, 5 = encoded extended-range Display-P3
    mode: u32,
    // 1 if the shader must apply the sRGB OETF itself (non-sRGB SDR format)
    encode_srgb: u32,
    image_aspect: f32,
    surface_aspect: f32,
    source_peak_nits: f32,
<<<<<<< HEAD:src/gpu/shader.wgsl
    rotation: u32,
    _padding1: u32,
    _padding2: u32,
=======
    zoom: f32,
    center_x: f32,
    center_y: f32,
>>>>>>> zoom:src/shader.wgsl
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var image_texture: texture_2d<f32>;
@group(0) @binding(2) var image_sampler: sampler;

// Linear BT.2020 (D65) to linear BT.709 / Display-P3 (D65).
const BT2020_TO_BT709 = mat3x3f(
    vec3f(1.660491, -0.124550, -0.018151),
    vec3f(-0.587641, 1.132900, -0.100579),
    vec3f(-0.072850, -0.008349, 1.118730),
);
const BT2020_TO_DISPLAYP3 = mat3x3f(
    vec3f(1.343578, -0.065298, 0.002822),
    vec3f(-0.282180, 1.075788, -0.019598),
    vec3f(-0.061398, -0.010490, 1.016777),
);

struct VertexOutput {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VertexOutput {
    // Fullscreen triangle. Constructed in a single expression: a local
    // `var out: VertexOutput` would hit the same naga ArrayStride/Offset
    // issue described above (structs get explicit member offsets).
    let x = f32(i32(vi & 1u) * 4 - 1);
    let y = f32(i32(vi >> 1u) * 4 - 1);
    return VertexOutput(vec4f(x, y, 0.0, 1.0), vec2f(x, -y) * 0.5 + 0.5);
}

// Standard sRGB OETF, valid for inputs in [0, 1]. `pow` is undefined for
// negative inputs, so callers must clamp first (the SDR path does).
fn srgb_oetf(c: vec3f) -> vec3f {
    let lo = c * 12.92;
    let hi = 1.055 * pow(c, vec3f(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c <= vec3f(0.0031308));
}

// Extended sRGB OETF: the sRGB transfer function continued beyond [0, 1] with
// odd (point) symmetry through the origin, so values >1.0 (brighter than SDR
// reference white) and <0.0 (out-of-gamut) are encoded rather than clamped.
// This is what the `ExtendedSrgb` color space (browser HDR canvas, Vulkan
// EXTENDED_SRGB_NONLINEAR, Metal ExtendedSRGB) expects on the wire.
fn srgb_oetf_extended(c: vec3f) -> vec3f {
    let s = sign(c);
    let a = abs(c);
    let lo = a * 12.92;
    let hi = 1.055 * pow(a, vec3f(1.0 / 2.4)) - 0.055;
    return s * select(hi, lo, a <= vec3f(0.0031308));
}

// SMPTE ST 2084 (PQ) OETF; input is luminance normalized to 10000 nits.
fn pq_oetf(y: vec3f) -> vec3f {
    let m1 = 0.1593017578125;
    let m2 = 78.84375;
    let c1 = 0.8359375;
    let c2 = 18.8515625;
    let c3 = 18.6875;
    let yp = pow(max(y, vec3f(0.0)), vec3f(m1));
    return pow((c1 + c2 * yp) / (1.0 + c3 * yp), vec3f(m2));
}

// BT.2100 HLG OETF; input is scene luminance normalized to 1000-nit peak.
fn hlg_oetf(y: vec3f) -> vec3f {
    let a = 0.17883277;
    let b = 0.28466892;
    let c = 0.55991073;
    let lo = sqrt(3.0 * y);
    let hi = a * log(12.0 * y - b) + c;
    return select(hi, lo, y <= vec3f(1.0 / 12.0));
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4f {
    // The decoder supplies linear BT.2020. Restore the source transfer's
    // luminance scale, then encode for the selected output surface color space.
<<<<<<< HEAD:src/gpu/shader.wgsl
    var uv = in.uv;
    let image_aspect = select(params.image_aspect, 1.0 / params.image_aspect, params.rotation == 1u);
    if params.surface_aspect > image_aspect {
        uv.x = (uv.x - 0.5) * (params.surface_aspect / image_aspect) + 0.5;
    } else {
        uv.y = (uv.y - 0.5) * (image_aspect / params.surface_aspect) + 0.5;
=======
    var fit = vec2f(1.0);
    if params.surface_aspect > params.image_aspect {
        fit.x = params.surface_aspect / params.image_aspect;
    } else {
        fit.y = params.image_aspect / params.surface_aspect;
>>>>>>> zoom:src/shader.wgsl
    }
    let uv = (in.uv - vec2f(0.5)) * fit / params.zoom
        + vec2f(params.center_x, params.center_y);
    var nits_2020 = vec3f(0.0);
    if all(uv >= vec2f(0.0)) && all(uv <= vec2f(1.0)) {
        let source_uv = select(uv, vec2f(uv.y, 1.0 - uv.x), params.rotation == 1u);
        let linear_2020 = textureSample(image_texture, image_sampler, source_uv).rgb;
        nits_2020 = linear_2020 * params.source_peak_nits;
    }

    var out: vec3f;
    switch params.mode {
        case 1u: {
            // scRGB uses linear BT.709 with 1.0 = 80 nits.
            out = (BT2020_TO_BT709 * nits_2020) / 80.0;
        }
        case 4u: {
            out = srgb_oetf_extended((BT2020_TO_BT709 * nits_2020) / 80.0);
        }
        case 5u: {
            out = srgb_oetf_extended((BT2020_TO_DISPLAYP3 * nits_2020) / 80.0);
        }
        case 2u: {
            // HDR10 already uses BT.2020; apply the PQ OETF directly.
            out = pq_oetf(nits_2020 / 10000.0);
        }
        case 3u: {
            // HLG already uses BT.2020; scale to its 1000-nit range and
            // apply the HLG OETF exactly once.
            out = hlg_oetf(min(nits_2020, vec3f(1000.0)) / 1000.0);
        }
        default: {
            // SDR sRGB: convert to BT.709 and clip at 100 nits.
            out = clamp((BT2020_TO_BT709 * nits_2020) / 100.0, vec3f(0.0), vec3f(1.0));
            if params.encode_srgb == 1u {
                out = srgb_oetf(out);
            }
        }
    }
    return vec4f(out, 1.0);
}
