struct Frame {
    size: vec2f,
    atlas: vec2f,
    // Where rows fade out under the controls: y of nothing and of all, at
    // the top and at the bottom.
    fade: vec4f,
    trail_color: vec4f,
    trail: array<vec4f, 2>,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var atlas: texture_2d<f32>;

struct Out {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
}

fn place(at: vec2f) -> vec4f {
    return vec4f(at.x / frame.size.x * 2.0 - 1.0, 1.0 - at.y / frame.size.y * 2.0, 0.0, 1.0);
}

@vertex
fn quad(
    @builtin(vertex_index) index: u32,
    @location(0) rect: vec4f,
    @location(1) uv: vec4u,
    @location(2) color: vec4f,
) -> Out {
    let corner = vec2f(f32(index & 1u), f32(index >> 1u));
    var out: Out;
    out.position = place(rect.xy + rect.zw * corner);
    out.uv = vec2f(uv.xy) + vec2f(uv.zw) * corner;
    out.color = color;
    return out;
}

fn shown(y: f32) -> f32 {
    let top = smoothstep(frame.fade.x, frame.fade.y, y);
    let bottom = 1.0 - smoothstep(frame.fade.z, frame.fade.w, y);
    return top * bottom;
}

@fragment
fn paint(in: Out) -> @location(0) vec4f {
    // Quads are whole pixels at one texel each, so there is no filtering.
    let texel = textureLoad(atlas, vec2i(in.uv), 0);
    return texel * vec4f(in.color.rgb * in.color.a, in.color.a) * shown(in.position.y);
}

@vertex
fn trail(@builtin(vertex_index) index: u32) -> Out {
    let pair = frame.trail[index >> 1u];
    var out: Out;
    out.position = place(select(pair.xy, pair.zw, (index & 1u) == 1u));
    out.color = frame.trail_color;
    return out;
}

@fragment
fn paint_trail(in: Out) -> @location(0) vec4f {
    return vec4f(in.color.rgb * in.color.a, in.color.a);
}

@group(1) @binding(0) var picture: texture_2d<f32>;
@group(1) @binding(1) var smooth_: sampler;

// Its colors are multiplied by their alpha already.
@fragment
fn paint_picture(in: Out) -> @location(0) vec4f {
    return textureSampleLevel(picture, smooth_, in.uv / 65535.0, 0.0) * shown(in.position.y);
}
