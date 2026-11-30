struct Uniforms {
    view_proj: mat4x4<f32>,
    light_dir: vec4<f32>,
    /// x: 1 to leave faces unlit (hidden line, consistent colors); y: 1 to
    /// shade them grey (shaded); z: what the unlit styles keep of a color
    /// in a cast shadow.
    style: vec4<f32>,
    /// The shaded style's greys, as displayed: x where no light reaches,
    /// y what a face square to the light adds, z a cast shadow's (never
    /// lighter than the face); w the opacity of the ground's shadows.
    shading: vec4<f32>,
    /// xyz: where the viewer is (w = 1), or the direction towards an
    /// orthographic viewer (w = 0).
    eye: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
// Material textures, one per layer (see `textures.rs`), and their sampler (repeating).
@group(0) @binding(1) var tex_layers: texture_2d_array<f32>;
@group(0) @binding(2) var tex_sampler: sampler;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    /// Surface pattern over the face (textures style): rgb its color, w its kind.
    @location(3) fg: vec4<f32>,
    @location(4) bg: vec4<f32>,
    /// Material texture: xy its coordinates in repeats, z its layer plus one (0 for none).
    @location(5) tex: vec4<f32>,
    /// Where the vertex is on its face, in meters, running on across the
    /// facets of a curved surface: what the surface patterns are laid along.
    @location(6) plane: vec2<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) plane: vec2<f32>,
    @location(3) fg: vec4<f32>,
    @location(4) bg: vec4<f32>,
    @location(5) tex: vec4<f32>,
};

// The target is a plain (non-sRGB) texture shown by egui, which expects
// gamma-encoded values: shade in linear space, then encode.
fn gamma_from_linear(rgb: vec3<f32>) -> vec3<f32> {
    let cutoff = rgb < vec3<f32>(0.0031308);
    let lower = rgb * vec3<f32>(12.92);
    let higher = vec3<f32>(1.055) * pow(rgb, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(higher, lower, cutoff);
}

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var o: VsOut;
    o.clip = u.view_proj * vec4<f32>(v.pos, 1.0);
    o.normal = v.normal;
    o.color = v.color;
    o.plane = v.plane;
    o.fg = v.fg;
    o.bg = v.bg;
    o.tex = v.tex;
    return o;
}

// How much of a line repeating every `spacing` covers coordinate `v`, with
// `w` the coordinate's change across a pixel (antialiased).
fn lines(v: f32, spacing: f32, w: f32) -> f32 {
    let d = abs(fract(v / spacing + 0.5) - 0.5) * spacing;
    return 1.0 - smoothstep(0.5 * w, 1.5 * w, d);
}

fn hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

// Scattered dots on a grid of `cell` meters, about `share` of the cells.
fn dots(uv: vec2<f32>, cell: f32, share: f32, w: f32) -> f32 {
    let c = floor(uv / cell);
    let center = (c + vec2<f32>(0.3 + 0.4 * hash(c + 7.0), 0.3 + 0.4 * hash(c + 13.0))) * cell;
    let r = 0.12 * cell;
    let inside = 1.0 - smoothstep(r - w, r + w, length(uv - center));
    return inside * step(1.0 - share, hash(c));
}

// Coverage of pattern `kind` (the order of `solids::Pattern::ALL`) at `uv`, in meters.
fn pattern(kind: f32, uv: vec2<f32>, w: f32) -> f32 {
    let k = i32(round(kind));
    let s = 0.15;
    var c = 0.0;
    if k == 1 {
        c = 1.0;
    } else if k == 2 {
        c = lines(uv.x + uv.y, s, w * 1.4);
    } else if k == 3 {
        c = lines(uv.x - uv.y, s, w * 1.4);
    } else if k == 4 {
        c = max(lines(uv.x + uv.y, s, w * 1.4), lines(uv.x - uv.y, s, w * 1.4));
    } else if k == 5 {
        c = lines(uv.y, s, w);
    } else if k == 6 {
        c = lines(uv.x, s, w);
    } else if k == 7 {
        c = max(lines(uv.x, 0.3, w), lines(uv.y, 0.3, w));
    } else if k == 8 {
        // Running bond: courses of 7.5 cm, bricks of 22.5 cm, every other course shifted half a brick.
        let row = floor(uv.y / 0.075);
        let odd = row - 2.0 * floor(row * 0.5);
        c = max(lines(uv.y, 0.075, w), lines(uv.x + odd * 0.1125, 0.225, w));
    } else if k == 9 {
        c = max(dots(uv, 0.06, 0.35, w), dots(uv + 0.031, 0.09, 0.2, w));
    } else if k == 10 {
        c = dots(uv, 0.025, 0.5, w);
    } else if k == 11 {
        // Batts: a zig-zag across the layer.
        c = lines(uv.y + abs(fract(uv.x / 0.1) - 0.5) * 0.1, 0.1, w * 1.4);
    } else if k == 12 {
        // Earth: a basket weave turned 45°, blocks of 30 cm with three strokes each.
        let t = vec2<f32>(uv.x + uv.y, uv.y - uv.x) * 0.70710678;
        let b = floor(t / 0.3);
        let f = t / 0.3 - b;
        let odd = (b.x + b.y) - 2.0 * floor((b.x + b.y) * 0.5);
        // Strokes across the block, kept off its edges.
        let across = mix(t.y, t.x, odd);
        let along = mix(f.x, f.y, odd);
        let inside = step(0.12, along) * step(along, 0.88);
        let fa = mix(f.y, f.x, odd);
        let strokes = lines(across, 0.075, w) * step(0.1, fa) * step(fa, 0.9);
        c = strokes * inside;
    }
    return c;
}

// A face's color before light: its own, its texture's, and its surface
// patterns over it. Call it in uniform control flow (derivatives, sampling).
fn surface(color: vec3<f32>, plane: vec2<f32>, fg: vec4<f32>, bg: vec4<f32>, tex: vec4<f32>) -> vec3<f32> {
    // The face's own plane coordinates, from its vertices: the shading
    // normal turns across a curved surface, so it cannot pick them.
    let uv = plane;
    // Derivatives in uniform control flow, before any branch.
    let fw = fwidth(uv);
    let w = max(max(fw.x, fw.y), 1e-5);
    // Sampled in uniform control flow too; used only where the face has a texture.
    let layer = max(i32(round(tex.z)) - 1, 0);
    let texel = textureSample(tex_layers, tex_sampler, tex.xy, layer);
    var base = color;
    if tex.z > 0.5 {
        base = texel.rgb;
    }
    if bg.w > 0.5 {
        base = mix(base, bg.rgb, pattern(bg.w, uv, w));
    }
    if fg.w > 0.5 {
        base = mix(base, fg.rgb, pattern(fg.w, uv, w));
    }
    return base;
}

// The shaded style's grey of a face at `facing` (the cosine of its angle to
// the light), as displayed: white square to it, the ambient grey turned away.
// The ends of edge lines. An edge between two facets of a curved surface
// (`tex.w` 1: the other facet's normal in `fg`, the edge's middle in `bg`)
// is drawn only as a silhouette: where, seen from its middle, one facet is
// turned to the viewer and the other away. Elsewhere both its ends go to
// one point outside the view.
@vertex
fn vs_edge(v: VsIn) -> VsOut {
    var o: VsOut;
    o.clip = u.view_proj * vec4<f32>(v.pos, 1.0);
    o.normal = v.normal;
    o.color = v.color;
    o.plane = v.plane;
    o.fg = vec4<f32>(0.0);
    o.bg = vec4<f32>(0.0);
    o.tex = vec4<f32>(0.0);
    if v.tex.w > 0.5 {
        // A point eye (w = 1), or the direction to an orthographic one (w = 0).
        let to_eye = select(u.eye.xyz, u.eye.xyz - v.bg.xyz, u.eye.w > 0.5);
        if dot(v.normal, to_eye) * dot(v.fg.xyz, to_eye) > 0.0 {
            o.clip = vec4<f32>(0.0, 0.0, 2.0, 1.0);
        }
    }
    return o;
}

fn shaded_grey(facing: f32) -> f32 {
    return u.shading.x + u.shading.y * clamp(facing, 0.0, 1.0);
}

// A face of the shaded style: its color (white, unless view graphics
// override it) as displayed, times its grey.
fn greyed(base: vec3<f32>, grey: f32, alpha: f32) -> vec4<f32> {
    return vec4<f32>(gamma_from_linear(base) * grey, alpha);
}

@fragment
fn fs_face(i: VsOut) -> @location(0) vec4<f32> {
    let n = normalize(i.normal);
    let base = surface(i.color.rgb, i.plane, i.fg, i.bg, i.tex);
    if u.style.y > 0.5 {
        return greyed(base, shaded_grey(dot(n, normalize(u.light_dir.xyz))), i.color.a);
    }
    let diffuse = max(dot(n, normalize(u.light_dir.xyz)), 0.0);
    // Hemispheric ambient keeps faces turned away from the sun readable.
    let sky = 0.5 + 0.5 * n.z;
    let lit = 0.30 + 0.60 * diffuse + 0.25 * sky;
    let k = select(lit, 1.0, u.style.x > 0.5);
    return vec4<f32>(gamma_from_linear(base * k), i.color.a);
}

@fragment
fn fs_edge(i: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(gamma_from_linear(i.color.rgb), 1.0);
}
