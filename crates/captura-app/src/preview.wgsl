// Per-pixel part of the photo pipeline (mirrors captura-core `process_pixels`, minus blur effects).
struct U { a: vec4<f32>, b: vec4<f32>, c: vec4<f32> }
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var<uniform> u: U;
@group(0) @binding(2) var<storage, read> luts: array<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

fn c01(v: f32) -> f32 { return clamp(v, 0.0, 1.0); }
fn sm(x: f32) -> f32 { return x * x * (3.0 - 2.0 * x); }
fn lum(c: vec3<f32>) -> f32 { return 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b; }
fn tone(v: f32) -> f32 {
    var i = 1023u;
    if (v <= 0.0) { i = 0u; } else if (v < 1.0) { i = u32(v * 1023.0 + 0.5); }
    return luts[768u + i];
}
fn via(k: u32, v: f32) -> f32 {
    var i = 255u;
    if (v <= 0.0) { i = 0u; } else if (v < 1.0) { i = u32(v * 255.0 + 0.5); }
    return luts[1792u + k * 256u + i];
}
fn heat(i: u32) -> vec3<f32> {
    switch i {
        case 0u: { return vec3<f32>(0.0, 0.0, 0.5); }
        case 1u: { return vec3<f32>(0.0, 0.6, 1.0); }
        case 2u: { return vec3<f32>(0.1, 0.9, 0.3); }
        case 3u: { return vec3<f32>(1.0, 0.95, 0.1); }
        case 4u: { return vec3<f32>(1.0, 0.35, 0.0); }
        default: { return vec3<f32>(0.9, 0.0, 0.0); }
    }
}

fn filt(id: u32, c: vec3<f32>, nx: f32, ny: f32) -> vec3<f32> {
    var r = c.r; var g = c.g; var b = c.b;
    switch id {
        case 1u: {
            let l = lum(c); let k = 1.4;
            r = l + (r - l) * k; g = l + (g - l) * k; b = l + (b - l) * k;
            r = sm(c01(r)) * 0.4 + r * 0.6; g = sm(c01(g)) * 0.4 + g * 0.6; b = sm(c01(b)) * 0.4 + b * 0.6;
        }
        case 2u: { r = r * 1.08 + 0.02; g = g * 1.02; b = b * 0.86; }
        case 3u: { r = r * 0.9; g = g * 0.99; b = b * 1.08 + 0.03; }
        case 4u: { let m = 0.3 * r + 0.59 * g + 0.11 * b; let l = sm(c01(m)) * 0.3 + m * 0.7; r = l; g = l; b = l; }
        case 5u: { let l = via(5u, via(5u, lum(c))); r = l; g = l; b = l; }
        case 6u: {
            let nr = 0.393 * r + 0.769 * g + 0.189 * b; let ng = 0.349 * r + 0.686 * g + 0.168 * b; let nb = 0.272 * r + 0.534 * g + 0.131 * b;
            r = nr * 0.9; g = ng * 0.9; b = nb * 0.9;
        }
        case 7u: { r = via(0u, r); g = via(1u, g); b = via(2u, b) * 0.8; }
        case 8u: {
            let t = (lum(c) - 0.5) * 0.35;
            r = r + t * 0.9; g = g + t * 0.15; b = b - t * 0.9;
            r = r * 0.95 + 0.02; b = b * 0.95 + 0.03;
        }
        case 9u: {
            let l = lum(c); let k = 1.35;
            r = via(5u, l + (r - l) * k); g = via(5u, l + (g - l) * k); b = via(5u, l + (b - l) * k) * 0.95;
            let dx = nx - 0.5; let dy = ny - 0.5;
            let v = 1.0 - min((dx * dx + dy * dy) * 2.2, 1.0) * 0.75;
            r = r * v; g = g * v; b = b * v;
        }
        case 10u: {
            let l = lum(c);
            r = via(4u, l + (r - l) * 0.65) * 1.04; g = via(4u, l + (g - l) * 0.65); b = via(4u, l + (b - l) * 0.65) * 0.9;
        }
        case 11u: { r = via(3u, r); g = via(3u, g); b = via(3u, b); }
        case 12u: { let l = c01(lum(c)); r = 0.10 + l * 0.90; g = 0.12 + l * 0.72; b = 0.32 + l * 0.24; }
        case 13u: { var l = c01(-0.25 * r + 1.45 * g - 0.2 * b); l = sm(l) * 0.5 + l * 0.5; r = l; g = l; b = l; }
        case 15u: {
            let l = c01(lum(c)) * 5.0;
            let i = min(u32(l), 4u);
            let t = l - f32(i);
            let h = mix(heat(i), heat(i + 1u), t);
            r = h.r; g = h.g; b = h.b;
        }
        case 16u: { let n = 4.0; r = floor(c01(r) * n + 0.5) / n; g = floor(c01(g) * n + 0.5) / n; b = floor(c01(b) * n + 0.5) / n; }
        case 17u: { r = 1.0 - r; g = 1.0 - g; b = 1.0 - b; }
        default: {}
    }
    return vec3<f32>(r, g, b);
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let xy = vec2<i32>(i32(floor(pos.x)), i32(floor(pos.y)));
    let dims = vec2<f32>(textureDimensions(src));
    let px = textureLoad(src, xy, 0);
    let ri = u32(px.r * 255.0 + 0.5); let gi = u32(px.g * 255.0 + 0.5); let bi = u32(px.b * 255.0 + 0.5);
    var c = vec3<f32>(tone(luts[ri]), tone(luts[256u + gi]), tone(luts[512u + bi]));
    let sat = u.a.z; let vib = u.a.w;
    if (sat != 1.0 || vib != 0.0) {
        let l = lum(c);
        let mx = max(c.r, max(c.g, c.b)); let mn = min(c.r, min(c.g, c.b));
        let f = sat * (1.0 + vib * (1.0 - c01((mx - mn) * 1.5)));
        c = vec3<f32>(l) + (c - vec3<f32>(l)) * f;
    }
    let nx = f32(xy.x) / max(dims.x - 1.0, 1.0);
    let ny = f32(xy.y) / max(dims.y - 1.0, 1.0);
    let fid = u32(u.b.w);
    if (fid != 0u) { c = c + (filt(fid, c, nx, ny) - c) * u.c.x; }
    let vig = u.b.x;
    if (vig != 0.0) {
        let dx = nx - 0.5; let dy = ny - 0.5;
        let dd = min((dx * dx + dy * dy) * 2.0, 1.0);
        let k = abs(vig) * pow(dd, 1.4) * 0.9;
        if (vig > 0.0) { c = c * (1.0 - k); } else { c = c + (vec3<f32>(1.0) - c) * k; }
    }
    let grain = u.b.y;
    if (grain != 0.0) {
        let gs = u.b.z;
        var s = u32(i32(floor(f32(xy.x) / gs))) * 374761393u + u32(i32(floor(f32(xy.y) / gs))) * 668265263u;
        s = (s ^ (s >> 13u)) * 1274126177u;
        s = s ^ (s >> 16u);
        let nz = (f32(s & 0xffffu) / 65535.0 - 0.5) * grain;
        c = c + vec3<f32>(nz);
    }
    return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
